import AppKit
import ApplicationServices

@_cdecl("bip_track_pointer")
func trackPointer() {
    DispatchQueue.main.async {
        // Preserve intermediate trackpad positions when crossing narrow controls.
        NSEvent.isMouseCoalescingEnabled = false
        NSApp.keyWindow?.acceptsMouseMovedEvents = true
        // Installed once at launch. New panels also need moves without a button down.
        _ = NotificationCenter.default.addObserver(
            forName: NSWindow.didBecomeKeyNotification, object: nil, queue: .main
        ) { notification in
            MainActor.assumeIsolated {
                (notification.object as? NSWindow)?.acceptsMouseMovedEvents = true
            }
        }
    }
}

struct BipWindow: Codable {
    let id: UInt32
    let pid: Int32
    let title: String
    let minimized: Bool
    let hidden: Bool
    let app: String
    let bundle: String
}

private func trustedForWindows() -> Bool {
    if #available(macOS 27.3, *) {
        // Dynamically resolve macOS 27.3+ constants so compilation succeeds on the macOS 26 SDK.
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        guard let keySym = dlsym(rtldDefault, "kAXTrustedCheckOptionTargetBundleIdentifier"),
              let allSym = dlsym(rtldDefault, "kAXTrustedCheckTargetAllApplications"),
              let key = keySym.assumingMemoryBound(to: Unmanaged<CFString>?.self).pointee?.takeUnretainedValue(),
              let all = allSym.assumingMemoryBound(to: Unmanaged<CFString>?.self).pointee?.takeUnretainedValue()
        else {
            return false
        }
        return AXIsProcessTrustedWithOptions([key as String: all] as CFDictionary)
    }
    return AXIsProcessTrusted()
}

private enum WindowServer {
    static func lookup<T>(_ name: String) -> T? {
        guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), name) else { return nil }
        return unsafeBitCast(symbol, to: T.self)
    }

    static let getID: (@convention(c) (AXUIElement, UnsafeMutablePointer<UInt32>) -> AXError)? =
        lookup("_AXUIElementGetWindow")
    static let connection: (@convention(c) () -> Int32)? = lookup("CGSMainConnectionID")
    static let spaces: (@convention(c) (Int32, Int32, CFArray) -> Unmanaged<CFArray>?)? =
        lookup("CGSCopySpacesForWindows")
    static let displays: (@convention(c) (Int32) -> Unmanaged<CFArray>?)? =
        lookup("CGSCopyManagedDisplaySpaces")
    static let process: (@convention(c) (pid_t, UnsafeMutablePointer<ProcessSerialNumber>) -> OSStatus)? =
        lookup("GetProcessForPID")
    static let front: (@convention(c) (UnsafePointer<ProcessSerialNumber>, UInt32, UInt32) -> OSStatus)? =
        lookup("_SLPSSetFrontProcessWithOptions")

    static func activeSpaces() -> Set<UInt64> {
        guard let connection, let displays,
              let screens = displays(connection())?.takeRetainedValue() as? [[String: Any]] else { return [] }
        return Set(screens.compactMap { screen in
            (screen["Current Space"] as? [String: Any])?["ManagedSpaceID"] as? UInt64
        })
    }

    static func onOtherSpace(_ id: UInt32, active: Set<UInt64>) -> Bool {
        guard let connection, let spaces,
              let ids = spaces(connection(), 7, [id] as CFArray)?.takeRetainedValue() as? [UInt64] else { return false }
        return !ids.isEmpty && active.isDisjoint(with: ids)
    }
}

private extension AXUIElement {
    var windowID: UInt32? {
        var id: UInt32 = 0
        guard WindowServer.getID?(self, &id) == .success, id != 0 else { return nil }
        return id
    }

    func attribute(_ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(self, name as CFString, &value) == .success else { return nil }
        return value
    }

    func windows() -> [AXUIElement]? {
        attribute(kAXWindowsAttribute) as? [AXUIElement]
    }

    func window(_ id: UInt32) -> AXUIElement? {
        windows()?.first {
            AXUIElementSetMessagingTimeout($0, 0.04)
            return $0.windowID == id
        }
    }

    var switchable: Bool {
        guard let role = attribute(kAXSubroleAttribute) as? String else { return true }
        return role == kAXStandardWindowSubrole || role == kAXDialogSubrole
    }
}

private struct Candidate {
    let id: UInt32
    let pid: pid_t
    let title: String
    let visible: Bool

    init?(_ row: [String: Any]) {
        guard let id = row[kCGWindowNumber as String] as? UInt32, id != 0,
              let pid = row[kCGWindowOwnerPID as String] as? pid_t, pid > 0, pid != getpid(),
              row[kCGWindowLayer as String] as? Int == 0,
              let bounds = row[kCGWindowBounds as String] as? NSDictionary,
              let frame = CGRect(dictionaryRepresentation: bounds), frame.width > 1, frame.height > 1
        else { return nil }
        self.id = id
        self.pid = pid
        title = row[kCGWindowName as String] as? String ?? ""
        visible = row[kCGWindowIsOnscreen as String] as? Bool == true
            && (row[kCGWindowAlpha as String] as? Double ?? 1) > 0
    }
}

private func candidates() -> [Candidate] {
    let rows = CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID)
    return (rows as? [[String: Any]] ?? []).compactMap(Candidate.init)
}

// Reconcile the first frame with WindowServer's front-to-back order. A new
// window can already be frontmost while its Accessibility lookup is pending.
func currentWindows(_ snapshot: [BipWindow], running: [NSRunningApplication]) -> [BipWindow] {
    let known = Dictionary(uniqueKeysWithValues: snapshot.map { ($0.id, $0) })
    let apps = Dictionary(uniqueKeysWithValues: running.map { ($0.processIdentifier, $0) })
    return candidates().compactMap { row in
        guard let app = apps[row.pid] else { return nil }
        if let window = known[row.id], window.pid == row.pid { return window }
        guard row.visible else { return nil }
        return BipWindow(id: row.id, pid: row.pid, title: row.title, minimized: false,
                         hidden: app.isHidden, app: app.localizedName ?? "", bundle: app.bundleIdentifier ?? "")
    }
}

private func inventory(_ rows: [Candidate], active: Set<UInt64>, deadline: DispatchTime) -> [BipWindow] {
    guard let pid = rows.first?.pid, let owner = NSRunningApplication(processIdentifier: pid),
          owner.activationPolicy == .regular, !owner.isTerminated else { return [] }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.04)
    var elements: [UInt32: AXUIElement] = [:]
    let listed = DispatchTime.now() < deadline ? app.windows() : nil
    for element in listed ?? [] {
        if DispatchTime.now() >= deadline { break }
        AXUIElementSetMessagingTimeout(element, 0.04)
        if let id = element.windowID { elements[id] = element }
    }
    let attributes = [kAXSubroleAttribute, kAXTitleAttribute, kAXMinimizedAttribute] as CFArray
    return rows.compactMap { row in
        var title = row.title
        var minimized = false
        if let element = elements[row.id] {
            var values: CFArray?
            if DispatchTime.now() < deadline,
               AXUIElementCopyMultipleAttributeValues(element, attributes, [], &values) == .success,
               let fields = values as? [Any], fields.count == 3 {
                if let role = fields[0] as? String, role != kAXStandardWindowSubrole,
                   role != kAXDialogSubrole { return nil }
                if let name = fields[1] as? String, !name.isEmpty { title = name }
                minimized = fields[2] as? Bool ?? false
            }
        } else {
            // AXWindows can omit other Spaces, but closed settings panels can
            // retain their WindowServer ID and membership on the active Space.
            if row.visible {
                guard listed == nil || WindowServer.getID == nil || DispatchTime.now() >= deadline else { return nil }
            } else if !WindowServer.onOtherSpace(row.id, active: active) { return nil }
        }
        let name = owner.localizedName ?? owner.bundleIdentifier ?? ""
        return BipWindow(id: row.id, pid: pid, title: title.isEmpty ? name : title,
                         minimized: minimized, hidden: owner.isHidden, app: name,
                         bundle: owner.bundleIdentifier ?? "")
    }
}

func bipWindows() -> [BipWindow] {
    guard trustedForWindows() else { return [] }
    let rows = candidates()
    let groups = Array(Dictionary(grouping: rows, by: \.pid).values)
    let active = WindowServer.activeSpaces()
    let deadline = DispatchTime.now() + .milliseconds(80)
    let lock = NSLock()
    var windows: [UInt32: BipWindow] = [:]
    // Query different processes in parallel, never the same app per window.
    DispatchQueue.concurrentPerform(iterations: groups.count) { index in
        let batch = inventory(groups[index], active: active, deadline: deadline)
        lock.withLock {
            for window in batch { windows[window.id] = window }
        }
    }
    return rows.compactMap { windows[$0.id] }
}

func bipFocusWindow(_ id: UInt32) -> Bool {
    guard id != 0, trustedForWindows(), WindowServer.getID != nil,
          let row = candidates().first(where: { $0.id == id }),
          let owner = NSRunningApplication(processIdentifier: row.pid),
          owner.activationPolicy == .regular, !owner.isTerminated else { return false }
    let app = AXUIElementCreateApplication(row.pid)
    AXUIElementSetMessagingTimeout(app, 0.1)
    var target = app.window(id)
    guard target?.switchable ?? (!row.visible && WindowServer.onOtherSpace(id, active: WindowServer.activeSpaces())) else { return false }
    if owner.isHidden { owner.unhide() }

    // Activating an app while its only window is in the Dock can leave it
    // frontmost with no key window, even after the restore animation ends.
    var visible = row.visible
    if let window = target, window.attribute(kAXMinimizedAttribute) as? Bool == true {
        guard AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanFalse) == .success else { return false }
        let end = DispatchTime.now() + .milliseconds(600)
        repeat {
            Thread.sleep(forTimeInterval: 0.02)
            visible = candidates().contains { $0.id == id && $0.visible }
        } while !visible && DispatchTime.now() < end
    }

    // App activation alone can pick a sibling on the current Space. Ask
    // WindowServer for this exact window, as a user-initiated switch.
    var psn = ProcessSerialNumber()
    if visible ||
        WindowServer.process?(row.pid, &psn) != noErr || WindowServer.front?(&psn, id, 0x200) != noErr {
        guard target != nil else { return false }
        owner.activate(options: [])
    }

    // NSRunningApplication.isActive is cached until the run loop advances.
    // Verify the frontmost window through live AX reads on this worker.
    let system = AXUIElementCreateSystemWide()
    AXUIElementSetMessagingTimeout(system, 0.1)
    let deadline = DispatchTime.now() + .milliseconds(700)
    repeat {
        if target == nil {
            target = app.window(id)
            if target?.switchable == false { return false }
        }
        if let window = target {
            AXUIElementSetMessagingTimeout(window, 0.1)
            AXUIElementSetAttributeValue(window, kAXMainAttribute as CFString, kCFBooleanTrue)
            AXUIElementSetAttributeValue(window, kAXFocusedAttribute as CFString, kCFBooleanTrue)
            AXUIElementPerformAction(window, kAXRaiseAction as CFString)
            AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
            var frontPID: pid_t = 0
            if let front = system.attribute(kAXFocusedApplicationAttribute),
               CFGetTypeID(front) == AXUIElementGetTypeID(),
               AXUIElementGetPid(front as! AXUIElement, &frontPID) == .success, frontPID == row.pid,
               let focused = app.attribute(kAXFocusedWindowAttribute),
               CFGetTypeID(focused) == AXUIElementGetTypeID(),
               (focused as! AXUIElement).windowID == id,
               window.attribute(kAXMinimizedAttribute) as? Bool != true { return true }
        }
        Thread.sleep(forTimeInterval: 0.03)
    } while DispatchTime.now() < deadline
    return false
}
