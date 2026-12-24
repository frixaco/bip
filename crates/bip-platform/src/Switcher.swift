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
private var current: AppSwitcher?

@_cdecl("bip_switcher")
func configureSwitcher(_ enabled: Bool, _ pictures: Bool, _ filter: UInt8,
                       _ trusted: @escaping @convention(c) () -> Bool) -> UInt8 {
    guard Thread.isMainThread else { return 3 }
    if enabled, let active = current, active.pictures == pictures, active.filter == filter,
       active.available, active.listening { return 0 }
    current?.stop()
    current = nil
    guard enabled else { return 0 }
    guard trusted() else { return 1 }
    let switcher = AppSwitcher(pictures, filter, trusted)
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
    private let panel = SwitcherPanel()
    private let workspace = NSWorkspace.shared
    private var port: CFMachPort?
    private var observer: NSObjectProtocol?
    private var monitor: Timer?
    private var recent: [pid_t] = []
    private var windows: [BipWindow] = []
    private var updating = false
    private var apps: [NSRunningApplication] = []
    private var selection = 0
    private var swallowed = Set<Int>()

    init(_ pictures: Bool, _ filter: UInt8, _ trusted: @escaping TrustCheck) {
        self.pictures = pictures
        self.filter = filter
        self.trusted = trusted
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
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        observer = workspace.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification,
            object: nil, queue: .main) { [weak self] note in
            if let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication {
                self?.record(app)
            }
        }
        if let front = workspace.frontmostApplication { record(front) }
        updateWindows()
        monitor = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            guard let self else { return }
            if !self.apps.isEmpty && (IsSecureEventInputEnabled() || !self.available) { self.cancel() }
            if !self.listening && self.available, let port = self.port { CGEvent.tapEnable(tap: port, enable: true) }
        }
        return true
    }

    func stop() {
        if let port { CFMachPortInvalidate(port) }
        if let observer { workspace.notificationCenter.removeObserver(observer) }
        monitor?.invalidate()
        cancel()
    }

    private func record(_ app: NSRunningApplication) {
        guard app.activationPolicy == .regular else { return }
        recent.removeAll { $0 == app.processIdentifier }
        recent.insert(app.processIdentifier, at: 0)
        if recent.count > 256 { recent.removeLast() }
        updateWindows()
    }

    private func updateWindows() {
        guard !updating else { return }
        updating = true
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let snapshot = bipWindows()
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.updating = false
                self.windows = snapshot
                if !self.apps.isEmpty { self.draw() }
            }
        }
    }

    private func begin(backwards: Bool) -> Bool {
        guard available else { return false }
        updateWindows()
        let owners = currentOwners(windows)
        let running = workspace.runningApplications.filter { $0.activationPolicy == .regular && !$0.isTerminated }
        if !pictures && filter == 1 && running.contains(where: {
            $0.bundleIdentifier == "com.apple.finder" && owners.contains($0.processIdentifier)
        }) { return false }
        let order = recent + windows.map(\.pid)
        func rank(_ app: NSRunningApplication) -> Int { order.firstIndex(of: app.processIdentifier) ?? Int.max }
        apps = running.filter {
            owners.contains($0.processIdentifier) || filter == 0 || (filter == 1 && $0.bundleIdentifier != "com.apple.finder")
        }.sorted { rank($0) < rank($1) }
        guard !apps.isEmpty else { return false }
        let front = workspace.frontmostApplication
        selection = backwards ? apps.count - 1 : (apps.first == front ? 1 % apps.count : 0)
        return true
    }

    private func draw() {
        guard apps.indices.contains(selection) else { return }
        let pid = apps[selection].processIdentifier
        panel.show(apps: apps, selected: selection, windows: windows.filter { $0.pid == pid }, pictures: pictures,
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
        if let first = own.first, own.allSatisfy(\.minimized) {
            DispatchQueue.global(qos: .userInitiated).async { _ = bipFocusWindow(first.id) }
        } else {
            if app.isHidden { app.unhide() }
            app.activate(options: [])
        }
    }

    private func handle(_ type: CGEventType, _ event: CGEvent) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput || IsSecureEventInputEnabled() {
            swallowed.removeAll()
            if !apps.isEmpty { cancel() }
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
        if repeating && swallowed.contains(key) && (apps.isEmpty || key == kVK_ANSI_Q || key == kVK_ANSI_H) { return true }
        if !repeating { swallowed.remove(key) }
        guard flags.contains(.maskCommand), flags.intersection([.maskAlternate, .maskControl, .maskSecondaryFn]).isEmpty else { return false }
        if apps.isEmpty {
            guard key == kVK_Tab, !repeating, begin(backwards: flags.contains(.maskShift)) else { return false }
        } else {
            switch key {
            case kVK_Tab, kVK_LeftArrow, kVK_RightArrow, kVK_UpArrow, kVK_DownArrow:
                let back = key == kVK_LeftArrow || key == kVK_UpArrow || (key == kVK_Tab && flags.contains(.maskShift))
                let next = selection + (back ? -1 : 1)
                if !repeating || apps.indices.contains(next) { selection = (next + apps.count) % apps.count }
            case kVK_Return, kVK_ANSI_KeypadEnter: commit(selection)
            case kVK_Escape: cancel()
            case kVK_ANSI_H, kVK_ANSI_Q:
                if !repeating {
                    let app = apps.remove(at: selection)
                    if key == kVK_ANSI_H { app.hide() } else { app.terminate() }
                    if apps.isEmpty { cancel() } else { selection %= apps.count }
                }
            default: return false
            }
        }
        swallowed.insert(key)
        DispatchQueue.main.async { [weak self] in self?.draw() }
        return true
    }
}
