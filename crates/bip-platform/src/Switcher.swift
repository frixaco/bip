import AppKit
import Carbon

@_cdecl("bip_windows")
func listWindows() -> UnsafeMutablePointer<CChar>? {
    guard let data = try? JSONEncoder().encode(bipWindows()) else { return nil }
    return strdup(String(decoding: data, as: UTF8.self))
}

@_cdecl("bip_focus_window")
func focusWindow(_ id: UInt32) -> Bool { bipFocusWindow(id) }

private typealias TrustCheck = @convention(c) () -> Bool
private typealias KeyDecider = @convention(c) (Bool, Int32, Bool, Bool) -> UInt8
private typealias InitialSelector = @convention(c) (Int32, Int32, Int32, Bool) -> Int32
private typealias SelectionStepper = @convention(c) (Int32, Int32, Bool, Bool) -> Int32
private var current: AppSwitcher?

/// Matches `switcher::KeyAction` in Rust (`crates/bip-platform/src/switcher.rs`).
private enum KeyAction: UInt8 {
    case passThrough = 0
    case beginForward = 1
    case beginBackward = 2
    case selectNext = 3
    case selectPrev = 4
    case commit = 5
    case cancel = 6
}

@_cdecl("bip_switcher")
func configureSwitcher(_ enabled: Bool, _ pictures: Bool, _ filter: UInt8,
                       _ trusted: @escaping @convention(c) () -> Bool,
                       _ decide: @escaping @convention(c) (Bool, Int32, Bool, Bool) -> UInt8,
                       _ initial: @escaping @convention(c) (Int32, Int32, Int32, Bool) -> Int32,
                       _ step: @escaping @convention(c) (Int32, Int32, Bool, Bool) -> Int32) -> UInt8 {
    guard Thread.isMainThread else { return 3 }
    if enabled, let active = current, active.pictures == pictures, active.filter == filter,
       active.available, active.listening { return 0 }
    current?.stop()
    current = nil
    guard enabled else { return 0 }
    guard trusted() else { return 1 }
    let switcher = AppSwitcher(pictures, filter, trusted, decide, initial, step)
    guard switcher.available else { return 2 }
    guard switcher.start() else { return 3 }
    current = switcher
    return 0
}

// All session state lives on the main run loop, independently of the NSH view lifetime.
private final class AppSwitcher {
    let pictures: Bool
    let filter: UInt8
    let trusted: TrustCheck
    let decide: KeyDecider
    let initial: InitialSelector
    let step: SelectionStepper
    private let panel = SwitcherPanel()
    private let workspace = NSWorkspace.shared
    private var port: CFMachPort?
    private var runLoopSource: CFRunLoopSource?
    private var observers: [NSObjectProtocol] = []
    private var monitor: Timer?
    private var knownOrder: [pid_t] = []
    private var recent: [pid_t] = []
    private var lastWindow: [pid_t: UInt32] = [:]
    private var windows: [BipWindow] = []
    private var updating = false
    private var pendingWindowRefresh = false
    private var drawScheduled = false
    private var apps: [NSRunningApplication] = []
    private var selection = 0
    private var swallowed = Set<Int>()

    init(_ pictures: Bool, _ filter: UInt8, _ trusted: @escaping TrustCheck,
         _ decide: @escaping KeyDecider, _ initial: @escaping InitialSelector,
         _ step: @escaping SelectionStepper) {
        self.pictures = pictures
        self.filter = filter
        self.trusted = trusted
        self.decide = decide
        self.initial = initial
        self.step = step
    }

    var available: Bool {
        trusted() && !workspace.runningApplications.contains {
            $0.localizedName?.lowercased() == "findertab" || $0.executableURL?.lastPathComponent.lowercased() == "findertab"
        }
    }

    var listening: Bool {
        guard let port else { return false }
        return CGEvent.tapIsEnabled(tap: port)
    }

    func start() -> Bool {
        let types: [CGEventType] = [.keyDown, .keyUp, .flagsChanged, .leftMouseDown, .rightMouseDown]
        let mask = types.reduce(CGEventMask(0)) { $0 | (1 << $1.rawValue) }
        guard let tap = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap,
            options: .defaultTap, eventsOfInterest: mask, callback: { _, type, event, _ in
                if current?.handle(type, event) == true { return nil }
                return Unmanaged.passUnretained(event)
            }, userInfo: nil), let source = CFMachPortCreateRunLoopSource(nil, tap, 0) else { return false }
        port = tap
        runLoopSource = source
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        observers = [
            workspace.notificationCenter.addObserver(
                forName: NSWorkspace.didActivateApplicationNotification,
                object: nil, queue: .main
            ) { [weak self] note in
                if let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication {
                    self?.trackActivation(app)
                }
                self?.updateWindows()
            },
            workspace.notificationCenter.addObserver(
                forName: NSWorkspace.didLaunchApplicationNotification,
                object: nil, queue: .main
            ) { [weak self] note in
                if let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication {
                    self?.trackLaunched(app)
                }
            },
            workspace.notificationCenter.addObserver(
                forName: NSWorkspace.didTerminateApplicationNotification,
                object: nil, queue: .main
            ) { [weak self] note in
                if let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication {
                    self?.knownOrder.removeAll { $0 == app.processIdentifier }
                    self?.recent.removeAll { $0 == app.processIdentifier }
                    self?.lastWindow[app.processIdentifier] = nil
                    self?.updateWindows()
                }
            },
        ]
        syncOrder(runningRegularApps())
        if let front = workspace.frontmostApplication { trackActivation(front) }
        updateWindows()
        let timer = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in
            guard let self else { return }
            let secureInput = IsSecureEventInputEnabled()
            // Never forcibly re-enable a tap disabled by user input; only
            // .tapDisabledByTimeout is re-enabled directly in handle().
            if !self.apps.isEmpty && (secureInput || !self.available) { self.cancel() }
        }
        RunLoop.main.add(timer, forMode: .common)
        monitor = timer
        return true
    }

    func stop() {
        if let port {
            CGEvent.tapEnable(tap: port, enable: false)
            CFMachPortInvalidate(port)
            self.port = nil
        }
        if let source = runLoopSource {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes)
            runLoopSource = nil
        }
        for observer in observers {
            workspace.notificationCenter.removeObserver(observer)
        }
        observers.removeAll()
        monitor?.invalidate()
        monitor = nil
        swallowed.removeAll()
        pendingWindowRefresh = false
        drawScheduled = false
        cancel()
    }

    private func runningRegularApps() -> [NSRunningApplication] {
        workspace.runningApplications.filter { $0.activationPolicy == .regular && !$0.isTerminated }
    }

    private func trackActivation(_ app: NSRunningApplication) {
        guard app.activationPolicy == .regular else { return }
        let pid = app.processIdentifier
        recent.removeAll { $0 == pid }
        recent.insert(pid, at: 0)
        lastWindow[pid] = nil
    }

    private func trackLaunched(_ app: NSRunningApplication) {
        guard app.activationPolicy == .regular, !app.isTerminated else { return }
        if !knownOrder.contains(app.processIdentifier) {
            knownOrder.append(app.processIdentifier)
        }
        updateWindows()
    }

    /// Keep launch order for the cards after the current and previous apps.
    private func syncOrder(_ running: [NSRunningApplication]) {
        let live = Set(running.map(\.processIdentifier))
        knownOrder.removeAll { !live.contains($0) }
        var tracked = Set(knownOrder)
        for app in running {
            let pid = app.processIdentifier
            if tracked.insert(pid).inserted {
                knownOrder.append(pid)
            }
        }
    }

    private func updateWindows() {
        if updating {
            pendingWindowRefresh = true
            return
        }
        updating = true
        pendingWindowRefresh = false
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let snapshot = bipWindows()
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.updating = false
                self.windows = snapshot
                if !self.apps.isEmpty { self.scheduleDraw() }
                if self.pendingWindowRefresh {
                    self.pendingWindowRefresh = false
                    self.updateWindows()
                }
            }
        }
    }

    private func begin(backwards: Bool) -> Bool {
        guard available else { return false }
        updateWindows()
        let running = runningRegularApps()
        windows = currentWindows(windows, running: running)
        let owners = Set(windows.map(\.pid))
        syncOrder(running)
        if !pictures && filter == 1 && running.contains(where: {
            $0.bundleIdentifier == "com.apple.finder" && owners.contains($0.processIdentifier)
        }) { return false }
        let eligible = running.filter {
            owners.contains($0.processIdentifier) || filter == 0 || (filter == 1 && $0.bundleIdentifier != "com.apple.finder")
        }
        guard !eligible.isEmpty else { return false }
        let front = workspace.frontmostApplication
        if let front {
            trackActivation(front)
            lastWindow[front.processIdentifier] = windows.first { $0.pid == front.processIdentifier }?.id
        }
        var byPID = Dictionary(uniqueKeysWithValues: eligible.map { ($0.processIdentifier, $0) })
        // Before the first activation, use the front-to-back window snapshot.
        let previous = recent.first { $0 != front?.processIdentifier && byPID[$0] != nil }
            ?? windows.first { $0.pid != front?.processIdentifier && byPID[$0.pid] != nil }?.pid
        // Freeze the visual order until release so cycling and clicks share the same indices.
        let leading = [front?.processIdentifier, previous].compactMap { $0 }
        apps = (leading + knownOrder).compactMap { byPID.removeValue(forKey: $0) }
        let frontIndex = apps.firstIndex { $0.processIdentifier == front?.processIdentifier } ?? -1
        let previousIndex = apps.firstIndex { $0.processIdentifier == previous } ?? -1
        selection = Int(initial(Int32(apps.count), Int32(frontIndex), Int32(previousIndex), backwards))
        return true
    }

    private func scheduleDraw() {
        guard !drawScheduled else { return }
        drawScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.drawScheduled = false
            self.draw()
        }
    }

    private func draw() {
        guard apps.indices.contains(selection) else { return }
        panel.show(apps: apps, selected: selection, windows: windows, pictures: pictures,
            pickApp: { [weak self] index in self?.commit(index) }, pickWindow: { [weak self] id in
                self?.cancel()
                DispatchQueue.global(qos: .userInitiated).async { _ = bipFocusWindow(id) }
            })
    }

    private func cancel() {
        apps.removeAll()
        panel.hide()
    }

    private func commit(_ index: Int) {
        guard apps.indices.contains(index) else { return }
        let app = apps[index]
        let own = windows.filter { $0.pid == app.processIdentifier }
        cancel()
        let remembered = own.first { $0.id == lastWindow[app.processIdentifier] }
        if let target = (own.count > 1 ? remembered : nil) ?? (own.allSatisfy(\.minimized) ? own.first : nil) {
            DispatchQueue.global(qos: .userInitiated).async { _ = bipFocusWindow(target.id) }
        } else {
            if app.isHidden { app.unhide() }
            app.activate(options: [])
        }
    }

    private func handle(_ type: CGEventType, _ event: CGEvent) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput || IsSecureEventInputEnabled() {
            swallowed.removeAll()
            if !apps.isEmpty { cancel() }
            if type == .tapDisabledByTimeout, available, !IsSecureEventInputEnabled(), let port {
                CGEvent.tapEnable(tap: port, enable: true)
            }
            return false
        }
        let flags = event.flags
        if type == .flagsChanged {
            if !flags.contains(.maskCommand) && !apps.isEmpty { commit(selection) }
            return false
        }
        if type == .leftMouseDown || type == .rightMouseDown {
            if !apps.isEmpty && !panel.containsMouse() { cancel() }
            return false
        }
        let key = Int(event.getIntegerValueField(.keyboardEventKeycode))
        if type == .keyUp { return swallowed.remove(key) != nil }
        let repeating = event.getIntegerValueField(.keyboardEventAutorepeat) != 0
        if repeating && swallowed.contains(key) && apps.isEmpty { return true }
        if !repeating { swallowed.remove(key) }

        // Arrow keys and Fn+Return (Keypad Enter) set .maskSecondaryFn automatically on Mac keyboards.
        let allowsFn = key == kVK_LeftArrow || key == kVK_RightArrow || key == kVK_UpArrow
            || key == kVK_DownArrow || key == kVK_ANSI_KeypadEnter
        let forbidden: CGEventFlags = allowsFn
            ? [.maskAlternate, .maskControl]
            : [.maskAlternate, .maskControl, .maskSecondaryFn]
        guard flags.contains(.maskCommand), flags.intersection(forbidden).isEmpty else { return false }

        let action = KeyAction(rawValue: decide(!apps.isEmpty, Int32(key), flags.contains(.maskShift), repeating))
            ?? .passThrough
        switch action {
        case .beginForward:
            guard begin(backwards: false) else { return false }
            swallowed.insert(key)
            scheduleDraw()
            return true
        case .beginBackward:
            guard begin(backwards: true) else { return false }
            swallowed.insert(key)
            scheduleDraw()
            return true
        case .selectNext:
            guard !apps.isEmpty else { return false }
            selection = Int(step(Int32(apps.count), Int32(selection), false, repeating))
            swallowed.insert(key)
            scheduleDraw()
            return true
        case .selectPrev:
            guard !apps.isEmpty else { return false }
            selection = Int(step(Int32(apps.count), Int32(selection), true, repeating))
            swallowed.insert(key)
            scheduleDraw()
            return true
        case .commit:
            commit(selection)
            swallowed.insert(key)
            return true
        case .cancel:
            cancel()
            swallowed.insert(key)
            return true
        case .passThrough:
            // While the switcher overlay is open, swallow unrecognized ⌘+<key> chords
            // (including H/Q from muscle memory) so they never leak to and quit/hide the frontmost app.
            if !apps.isEmpty {
                swallowed.insert(key)
                return true
            }
            return false
        }
    }
}
