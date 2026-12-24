import AppKit
import ScreenCaptureKit

private final class SwitcherButton: NSButton {
    var pick: (() -> Void)?

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    @objc func choose() { pick?() }
}

final class SwitcherPanel {
    private let panel = NSPanel(
        contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered, defer: true)
    private let glass = NSGlassEffectView()
    private var capture: Task<Void, Never>?

    init() {
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.hidesOnDeactivate = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.animationBehavior = .none
        glass.cornerRadius = 26
        panel.contentView = glass
    }

    func containsMouse() -> Bool {
        panel.isVisible && panel.frame.contains(NSEvent.mouseLocation)
    }

    func hide() {
        capture?.cancel()
        capture = nil
        panel.orderOut(nil)
        glass.contentView = nil
    }

    func show(
        apps: [NSRunningApplication], selected: Int, windows: [BipWindow], pictures: Bool,
        pickApp: @escaping (Int) -> Void, pickWindow: @escaping (UInt32) -> Void
    ) {
        let mouse = NSEvent.mouseLocation
        guard apps.indices.contains(selected),
              let screen = NSScreen.screens.first(where: { $0.frame.contains(mouse) }) ?? NSScreen.main
        else { return hide() }

        capture?.cancel()
        let app = apps[selected]
        let name = app.localizedName ?? app.bundleIdentifier ?? "Application"
        let previews = pictures && !windows.isEmpty
        let visible = screen.visibleFrame
        let iconStep: CGFloat = 76
        let cardStep: CGFloat = 188
        let iconsWidth = CGFloat(apps.count) * iconStep
        let cardsWidth = previews ? CGFloat(windows.count) * cardStep : 0
        let width = min(floor(visible.width * 0.92) - 32, 912, max(196, iconsWidth, cardsWidth))
        let height: CGFloat = previews ? 280 : 130
        let frame = NSRect(x: (visible.midX - width / 2 - 16).rounded(),
                           y: (visible.midY - height / 2).rounded(), width: width + 32, height: height)
        let content = NSView(frame: NSRect(origin: .zero, size: frame.size))
        let icons = strip(in: content, y: height - 86, height: 72, width: iconsWidth,
                          center: (CGFloat(selected) + 0.5) * iconStep)
        for (index, running) in apps.enumerated() {
            let tile = NSView(frame: NSRect(x: CGFloat(index) * iconStep + 2, y: 0, width: 72, height: 72))
            if index == selected {
                tile.wantsLayer = true
                tile.layer?.cornerRadius = 18
                tile.layer?.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(0.22).cgColor
                tile.layer?.borderColor = NSColor.controlAccentColor.withAlphaComponent(0.75).cgColor
                tile.layer?.borderWidth = 1.5
            }
            let icon = NSImageView(frame: tile.bounds.insetBy(dx: 5, dy: 5))
            icon.imageScaling = .scaleProportionallyUpOrDown
            icon.image = running.icon ?? NSImage(named: NSImage.applicationIconName)
            tile.addSubview(icon)
            button(on: tile, label: running.localizedName ?? running.bundleIdentifier ?? "Application") {
                pickApp(index)
            }
            icons.addSubview(tile)
        }
        let heading = label(name, frame: NSRect(x: 16, y: height - 115, width: width, height: 20))
        heading.font = .systemFont(ofSize: 15, weight: .semibold)
        content.addSubview(heading)

        var targets: [(BipWindow, NSImageView)] = []
        if previews {
            let cards = strip(in: content, y: 14, height: 138, width: cardsWidth, center: 0)
            for (index, window) in windows.enumerated() {
                let card = NSView(frame: NSRect(x: CGFloat(index) * cardStep + 4, y: 0,
                                                 width: cardStep - 8, height: 138))
                let image = NSImageView(frame: NSRect(x: 0, y: 26, width: card.bounds.width, height: 112))
                image.wantsLayer = true
                image.layer?.cornerRadius = 10
                image.layer?.masksToBounds = true
                image.layer?.backgroundColor = NSColor.labelColor.withAlphaComponent(0.07).cgColor
                image.image = app.icon ?? NSImage(named: NSImage.applicationIconName)
                image.imageScaling = .scaleProportionallyDown
                card.addSubview(image)
                let title = window.title.isEmpty ? "\(name) \(index + 1)" : window.title
                card.addSubview(label(title, frame: NSRect(x: 2, y: 3, width: card.bounds.width - 4, height: 17)))
                button(on: card, label: title) { pickWindow(window.id) }
                cards.addSubview(card)
                targets.append((window, image))
            }
        }
        panel.setFrame(frame, display: false)
        glass.contentView = content
        panel.orderFrontRegardless()
        if previews { capture = Task { await Self.loadPreviews(targets) } }
    }

    @MainActor
    private static func loadPreviews(_ targets: [(BipWindow, NSImageView)]) async {
        guard !Task.isCancelled, CGPreflightScreenCaptureAccess(),
              let sources = try? await SCShareableContent.excludingDesktopWindows(
                true, onScreenWindowsOnly: false) else { return }
        for (window, view) in targets {
            guard !Task.isCancelled else { return }
            guard let source = sources.windows.first(where: {
                $0.windowID == window.id && $0.owningApplication?.processID == window.pid
            }), !source.frame.isEmpty else { continue }
            let filter = SCContentFilter(desktopIndependentWindow: source)
            let config = SCStreamConfiguration()
            let scale = 2 * min(view.bounds.width / source.frame.width,
                                view.bounds.height / source.frame.height)
            config.width = max(1, Int(source.frame.width * scale))
            config.height = max(1, Int(source.frame.height * scale))
            config.ignoreShadowsSingleWindow = true
            config.showsCursor = false
            guard let image = try? await SCScreenshotManager.captureImage(
                contentFilter: filter, configuration: config) else { continue }
            // ScreenCaptureKit may finish after another Tab or dismissal.
            guard !Task.isCancelled else { return }
            view.image = NSImage(cgImage: image, size: .zero)
        }
    }

    private func strip(in parent: NSView, y: CGFloat, height: CGFloat, width: CGFloat,
                       center: CGFloat) -> NSView {
        let viewport = min(width, parent.bounds.width - 32)
        let scroll = NSScrollView(frame: NSRect(x: parent.bounds.midX - viewport / 2, y: y,
                                                width: viewport, height: height))
        scroll.drawsBackground = false
        scroll.scrollerStyle = .overlay
        scroll.hasHorizontalScroller = width > viewport
        scroll.autohidesScrollers = true
        let row = NSView(frame: NSRect(x: 0, y: 0, width: width, height: height))
        scroll.documentView = row
        parent.addSubview(scroll)
        row.scroll(NSPoint(x: min(width - viewport, max(0, center - viewport / 2)), y: 0))
        return row
    }

    private func label(_ text: String, frame: NSRect) -> NSTextField {
        let field = NSTextField(labelWithString: text)
        field.frame = frame
        field.alignment = .center
        field.lineBreakMode = .byTruncatingTail
        field.font = .systemFont(ofSize: 12, weight: .medium)
        return field
    }

    private func button(on tile: NSView, label: String, pick: @escaping () -> Void) {
        let button = SwitcherButton(frame: tile.bounds)
        button.isTransparent = true
        button.setAccessibilityLabel(label)
        button.toolTip = label
        button.pick = pick
        button.target = button
        button.action = #selector(SwitcherButton.choose)
        tile.addSubview(button)
    }
}
