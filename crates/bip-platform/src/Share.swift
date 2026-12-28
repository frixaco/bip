import AppKit

// Claim the picker before queuing UI work. Never replace a file while the
// user is choosing where to send it.
private let shareSlot = DispatchSemaphore(value: 1)

@_cdecl("bip_share_file")
func shareFile(_ url: NSURL) -> Bool {
    guard shareSlot.wait(timeout: .now()) == .success else { return false }
    DispatchQueue.main.async {
        FileShare.present(url as URL)
    }
    return true
}

// A socket request can arrive without a visible palette. Keep the picker and
// its anchor alive until AppKit reports a selection or cancellation.
@MainActor
private final class FileShare: NSObject, @preconcurrency NSSharingServicePickerDelegate {
    private static var current: FileShare?
    private let picker: NSSharingServicePicker
    private let anchor: NSPanel

    static func present(_ url: URL) {
        guard let screen = NSScreen.screens.first(where: { $0.frame.contains(NSEvent.mouseLocation) })
            ?? NSScreen.main else {
            shareSlot.signal()
            return
        }
        let share = FileShare(url, screen.visibleFrame)
        current = share
        share.anchor.orderFrontRegardless()
        let view = share.anchor.contentView!
        share.picker.show(relativeTo: view.bounds, of: view, preferredEdge: .minY)
    }

    private init(_ url: URL, _ frame: NSRect) {
        picker = NSSharingServicePicker(items: [url])
        anchor = NSPanel(
            contentRect: NSRect(x: frame.midX, y: frame.maxY - frame.height / 4, width: 1, height: 1),
            styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        super.init()
        anchor.isOpaque = false
        anchor.backgroundColor = .clear
        anchor.hasShadow = false
        anchor.ignoresMouseEvents = true
        picker.delegate = self
    }

    func sharingServicePicker(_ picker: NSSharingServicePicker, didChoose service: NSSharingService?) {
        guard Self.current === self else { return }
        anchor.orderOut(nil)
        Self.current = nil
        shareSlot.signal()
    }
}
