import AppKit
import ScreenCaptureKit

private final class SwitcherButton: NSButton {
    var pick: (() -> Void)?

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    @objc func choose() { pick?() }
}

/// V5 Clean Pass palette values (mirroring `theme.json` dark & light tokens).
private struct SwitcherPalette {
    let amber: NSColor
    let amberTint: NSColor
    let surfaceGlass: NSColor
    let surfaceOpaque: NSColor
    let border: NSColor
    let card: NSColor
    let divider: NSColor
    let thumbBackdrop: NSColor
    let foreground: NSColor
    let secondary: NSColor

    static func current(for appearance: NSAppearance) -> SwitcherPalette {
        let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        if dark {
            return SwitcherPalette(
                amber: NSColor(srgbRed: 245 / 255, green: 158 / 255, blue: 11 / 255, alpha: 1),
                amberTint: NSColor(srgbRed: 245 / 255, green: 158 / 255, blue: 11 / 255, alpha: 0.14),
                surfaceGlass: NSColor(srgbRed: 24 / 255, green: 25 / 255, blue: 28 / 255, alpha: 0.80),
                surfaceOpaque: NSColor(srgbRed: 24 / 255, green: 25 / 255, blue: 28 / 255, alpha: 1),
                border: NSColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.12),
                card: NSColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.055),
                divider: NSColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.075),
                thumbBackdrop: NSColor(srgbRed: 0, green: 0, blue: 0, alpha: 0.24),
                foreground: NSColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.93),
                secondary: NSColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.69)
            )
        }
        return SwitcherPalette(
            amber: NSColor(srgbRed: 217 / 255, green: 119 / 255, blue: 6 / 255, alpha: 1),
            amberTint: NSColor(srgbRed: 217 / 255, green: 119 / 255, blue: 6 / 255, alpha: 0.12),
            surfaceGlass: NSColor(srgbRed: 246 / 255, green: 247 / 255, blue: 249 / 255, alpha: 0.82),
            surfaceOpaque: NSColor(srgbRed: 244 / 255, green: 245 / 255, blue: 247 / 255, alpha: 1),
            border: NSColor(srgbRed: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.12),
            card: NSColor(srgbRed: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.045),
            divider: NSColor(srgbRed: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.08),
            thumbBackdrop: NSColor(srgbRed: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.055),
            foreground: NSColor(srgbRed: 17 / 255, green: 18 / 255, blue: 21 / 255, alpha: 1),
            secondary: NSColor(srgbRed: 17 / 255, green: 18 / 255, blue: 21 / 255, alpha: 0.72)
        )
    }
}

private struct PreviewSlot {
    let window: BipWindow
    let imageView: NSImageView
    let placeholder: NSImageView
    var showBadge: (() -> Void)?
}

private struct RenderedTile {
    let view: NSView
    let iconLabel: NSTextField?
}

private struct RenderedLayout {
    let appPids: [pid_t]
    let windowIds: [UInt32]
    let pictures: Bool
    let darkAppearance: Bool
    let reduceTransparency: Bool
    let hasSubStrip: Bool
    let palette: SwitcherPalette
    let tiles: [RenderedTile]
    let row: NSView
    let viewportWidth: CGFloat
    let rowWidth: CGFloat
    let tileStep: CGFloat
    let tileWidth: CGFloat
    var selected: Int
}

/// Zero-chrome Liquid Glass floating App Switcher tray (V5 Clean Pass / Decision 9).
final class SwitcherPanel {
    private static let trayCornerRadius: CGFloat = 22
    private static let trayPadding: CGFloat = 16
    private static let focusBorderWidth: CGFloat = 2
    private static let cardCornerRadius: CGFloat = 14
    private static let thumbCornerRadius: CGFloat = 10

    private let panel = NSPanel(
        contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered, defer: true)
    private var capture: Task<Void, Never>?
    private var renderGeneration: UInt64 = 0
    private var activeScreen: NSScreen?
    private var previewCache: [UInt32: (pid: pid_t, image: NSImage)] = [:]
    private var rendered: RenderedLayout?

    init() {
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.hidesOnDeactivate = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.animationBehavior = .none
        panel.setAccessibilityLabel("App Switcher")
    }

    func containsMouse() -> Bool {
        panel.isVisible && panel.frame.contains(NSEvent.mouseLocation)
    }

    func hide() {
        renderGeneration &+= 1
        capture?.cancel()
        capture = nil
        activeScreen = nil
        rendered = nil
        panel.orderOut(nil)
        panel.contentView = nil
    }

    private func screenForSession() -> NSScreen? {
        if let active = activeScreen, NSScreen.screens.contains(active) {
            return active
        }
        let mouse = NSEvent.mouseLocation
        let picked = NSScreen.screens.first(where: { $0.frame.contains(mouse) })
            ?? NSScreen.screens.first(where: {
                mouse.x >= $0.frame.minX && mouse.x <= $0.frame.maxX
                    && mouse.y >= $0.frame.minY && mouse.y <= $0.frame.maxY
            })
            ?? NSScreen.main
            ?? NSScreen.screens.first
        activeScreen = picked
        return picked
    }

    func show(
        apps: [NSRunningApplication], selected: Int, windows: [BipWindow], pictures: Bool,
        pickApp: @escaping (Int) -> Void, pickWindow: @escaping (UInt32) -> Void
    ) {
        guard apps.indices.contains(selected),
              let screen = screenForSession()
        else { return hide() }

        let darkAppearance = panel.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let reduceTransparency = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
        let appPids = apps.map(\.processIdentifier)
        let windowIds = windows.map(\.id)

        var byPid: [pid_t: [BipWindow]] = [:]
        for window in windows {
            byPid[window.pid, default: []].append(window)
        }
        let selectedWindows = byPid[apps[selected].processIdentifier] ?? []
        let showSubStrip = pictures && selectedWindows.count > 1

        // Fast path: when only selection moves and the tray structure is unchanged,
        // update tile focus styling and scroll offset in place without rebuilding AppKit views
        // or cancelling in-flight thumbnail captures.
        if var layout = rendered,
           layout.pictures == pictures,
           layout.darkAppearance == darkAppearance,
           layout.reduceTransparency == reduceTransparency,
           layout.hasSubStrip == showSubStrip,
           !showSubStrip || layout.selected == selected,
           layout.appPids == appPids,
           layout.windowIds == windowIds,
           layout.tiles.indices.contains(selected)
        {
            if layout.selected != selected {
                if layout.tiles.indices.contains(layout.selected) {
                    let prev = layout.tiles[layout.selected]
                    styleTile(prev.view, selected: false, palette: layout.palette, opaqueUnselected: pictures)
                    prev.iconLabel?.font = .systemFont(ofSize: 11.5, weight: .medium)
                }
                let next = layout.tiles[selected]
                styleTile(next.view, selected: true, palette: layout.palette, opaqueUnselected: pictures)
                next.iconLabel?.font = .systemFont(ofSize: 11.5, weight: .semibold)
                let center = CGFloat(selected) * layout.tileStep + layout.tileWidth / 2
                let maxScroll = max(0, layout.rowWidth - layout.viewportWidth)
                layout.row.scroll(NSPoint(x: min(maxScroll, max(0, center - layout.viewportWidth / 2)), y: 0))
                layout.selected = selected
                rendered = layout
            }
            return
        }

        renderGeneration &+= 1
        let generation = renderGeneration
        capture?.cancel()
        capture = nil
        rendered = nil

        // Keep the last frame only for live windows belonging to the same process.
        // Start source discovery while AppKit lays out the tray, never while idle.
        let canCapture = pictures && !windows.isEmpty && CGPreflightScreenCaptureAccess()
        if canCapture {
            previewCache = previewCache.filter { id, cached in
                byPid[cached.pid]?.contains { $0.id == id } == true
            }
        } else {
            previewCache.removeAll()
        }
        let sources = canCapture ? Task.detached(priority: .userInitiated) {
            try? await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: false)
        } : nil

        let palette = SwitcherPalette.current(for: panel.effectiveAppearance)
        let visible = screen.visibleFrame
        let maxTrayWidth = min(floor(visible.width * 0.90), 960)
        let innerMaxWidth = max(1, maxTrayWidth - Self.trayPadding * 2)
        let backingScale = max(1, screen.backingScaleFactor)

        let content: NSView
        let frameSize: NSSize
        var previewTargets: [PreviewSlot] = []
        var renderedTiles: [RenderedTile] = []
        var primaryRowView: NSView?
        var primaryViewportWidth: CGFloat = 0
        var primaryRowTotalWidth: CGFloat = 0
        var primaryTileStep: CGFloat = 0
        var primaryTileWidth: CGFloat = 0

        if pictures {
            let tileWidth: CGFloat = 192
            let tileHeight: CGFloat = 156
            let tileGap: CGFloat = 10
            let tileStep = tileWidth + tileGap
            let primaryRowWidth = CGFloat(apps.count) * tileStep - tileGap

            let subWidth: CGFloat = 156
            let subHeight: CGFloat = 112
            let subGap: CGFloat = 8
            let subStep = subWidth + subGap
            let subRowWidth = showSubStrip ? CGFloat(selectedWindows.count) * subStep - subGap : 0

            let innerWidth = min(innerMaxWidth, max(tileWidth, primaryRowWidth, subRowWidth))
            let totalWidth = innerWidth + Self.trayPadding * 2
            let dividerBlock: CGFloat = 21 // 10pt + 1pt hairline + 10pt
            let totalHeight = showSubStrip
                ? Self.trayPadding * 2 + tileHeight + dividerBlock + subHeight
                : Self.trayPadding * 2 + tileHeight

            frameSize = NSSize(width: totalWidth.rounded(), height: totalHeight.rounded())
            content = NSView(frame: NSRect(origin: .zero, size: frameSize))

            let primaryY = showSubStrip
                ? Self.trayPadding + subHeight + dividerBlock
                : Self.trayPadding
            let primaryRow = strip(
                in: content,
                y: primaryY,
                height: tileHeight,
                width: primaryRowWidth,
                maxViewport: innerWidth,
                center: CGFloat(selected) * tileStep + tileWidth / 2
            )
            primaryRowView = primaryRow
            primaryViewportWidth = min(primaryRowWidth, innerWidth)
            primaryRowTotalWidth = primaryRowWidth
            primaryTileStep = tileStep
            primaryTileWidth = tileWidth

            // Prioritize selected app's preview target first so it renders immediately.
            var selectedTargets: [PreviewSlot] = []
            var otherTargets: [PreviewSlot] = []

            for (index, running) in apps.enumerated() {
                let appName = running.localizedName ?? running.bundleIdentifier ?? "Application"
                let appIcon = running.icon ?? NSImage(named: NSImage.applicationIconName)
                let primaryWindow = byPid[running.processIdentifier]?.first
                let isSelected = index == selected

                let tile = NSView(frame: NSRect(
                    x: CGFloat(index) * tileStep, y: 0, width: tileWidth, height: tileHeight))
                styleTile(tile, selected: isSelected, palette: palette, opaqueUnselected: true)

                let thumbBox = makeThumbnailContainer(
                    frame: NSRect(x: 8, y: 44, width: tileWidth - 16, height: 104),
                    cornerRadius: Self.thumbCornerRadius,
                    icon: appIcon,
                    iconSize: 56,
                    cachedImage: primaryWindow.flatMap { previewCache[$0.id]?.image },
                    palette: palette
                )
                tile.addSubview(thumbBox.container)

                // With no picture the app icon is already centered above the caption.
                let badge = NSImageView(frame: NSRect(x: 10, y: 10, width: 24, height: 24))
                badge.imageScaling = .scaleProportionallyUpOrDown
                badge.image = appIcon
                tile.addSubview(badge)

                let windowTitle = primaryWindow?.title ?? ""
                let hasDistinctTitle = !windowTitle.isEmpty && windowTitle != appName
                let nameLabel = label(
                    appName,
                    frame: NSRect(x: 10, y: hasDistinctTitle ? 22 : 14, width: tileWidth - 20, height: 16),
                    font: .systemFont(ofSize: 12, weight: .semibold),
                    color: palette.foreground,
                    alignment: .center
                )
                tile.addSubview(nameLabel)
                var caption = [nameLabel]
                if hasDistinctTitle {
                    let titleLabel = label(
                        windowTitle,
                        frame: NSRect(x: 10, y: 6, width: tileWidth - 20, height: 16),
                        font: .systemFont(ofSize: 12, weight: .regular),
                        color: palette.secondary,
                        alignment: .center
                    )
                    tile.addSubview(titleLabel)
                    caption.append(titleLabel)
                }
                badge.isHidden = true
                func showBadge() {
                    badge.isHidden = false
                    for field in caption {
                        field.alignment = .left
                        field.frame.origin.x = badge.frame.maxX + 4
                        field.frame.size.width = tileWidth - field.frame.minX - 10
                    }
                }
                if thumbBox.imageView.image != nil {
                    showBadge()
                }
                if canCapture, let window = primaryWindow {
                    let slot = PreviewSlot(
                        window: window,
                        imageView: thumbBox.imageView,
                        placeholder: thumbBox.placeholder,
                        showBadge: showBadge
                    )
                    if isSelected { selectedTargets.append(slot) } else { otherTargets.append(slot) }
                }

                let accessibleTitle = hasDistinctTitle ? "\(appName) — \(windowTitle)" : appName
                button(on: tile, label: accessibleTitle) { pickApp(index) }
                primaryRow.addSubview(tile)
                renderedTiles.append(RenderedTile(view: tile, iconLabel: nil))
            }

            if showSubStrip {
                let divider = NSView(frame: NSRect(
                    x: Self.trayPadding, y: Self.trayPadding + subHeight + 10,
                    width: innerWidth, height: 1))
                divider.wantsLayer = true
                divider.layer?.backgroundColor = palette.divider.cgColor
                content.addSubview(divider)

                let subRow = strip(
                    in: content,
                    y: Self.trayPadding,
                    height: subHeight,
                    width: subRowWidth,
                    maxViewport: innerWidth,
                    center: 0
                )
                let selectedApp = apps[selected]
                let selectedName = selectedApp.localizedName ?? selectedApp.bundleIdentifier ?? "Application"
                let selectedIcon = selectedApp.icon ?? NSImage(named: NSImage.applicationIconName)

                for (index, window) in selectedWindows.enumerated() {
                    let card = NSView(frame: NSRect(
                        x: CGFloat(index) * subStep, y: 0, width: subWidth, height: subHeight))
                    card.wantsLayer = true
                    card.layer?.cornerRadius = 12
                    card.layer?.backgroundColor = palette.card.cgColor
                    card.layer?.borderColor = palette.divider.cgColor
                    card.layer?.borderWidth = 1

                    let thumbBox = makeThumbnailContainer(
                        frame: NSRect(x: 6, y: 28, width: subWidth - 12, height: 78),
                        cornerRadius: 8,
                        icon: selectedIcon,
                        iconSize: 32,
                        cachedImage: previewCache[window.id]?.image,
                        palette: palette
                    )
                    card.addSubview(thumbBox.container)

                    if canCapture {
                        selectedTargets.append(PreviewSlot(
                            window: window,
                            imageView: thumbBox.imageView,
                            placeholder: thumbBox.placeholder
                        ))
                    }

                    let title = window.title.isEmpty ? "\(selectedName) \(index + 1)" : window.title
                    card.addSubview(label(
                        title,
                        frame: NSRect(x: 8, y: 6, width: subWidth - 16, height: 16),
                        font: .systemFont(ofSize: 12, weight: .medium),
                        color: palette.foreground,
                        alignment: .center
                    ))
                    button(on: card, label: title) { pickWindow(window.id) }
                    subRow.addSubview(card)
                }
            }

            previewTargets = selectedTargets + otherTargets
        } else {
            // Icons-only mode (`window_pictures = false`): clean single row of icon tiles.
            let tileWidth: CGFloat = 88
            let tileHeight: CGFloat = 96
            let tileGap: CGFloat = 8
            let tileStep = tileWidth + tileGap
            let iconsWidth = CGFloat(apps.count) * tileStep - tileGap
            let innerWidth = min(innerMaxWidth, max(tileWidth, iconsWidth))
            let totalWidth = innerWidth + Self.trayPadding * 2
            let totalHeight = tileHeight + Self.trayPadding * 2

            frameSize = NSSize(width: totalWidth.rounded(), height: totalHeight.rounded())
            content = NSView(frame: NSRect(origin: .zero, size: frameSize))

            let iconsRow = strip(
                in: content,
                y: Self.trayPadding,
                height: tileHeight,
                width: iconsWidth,
                maxViewport: innerWidth,
                center: CGFloat(selected) * tileStep + tileWidth / 2
            )
            primaryRowView = iconsRow
            primaryViewportWidth = min(iconsWidth, innerWidth)
            primaryRowTotalWidth = iconsWidth
            primaryTileStep = tileStep
            primaryTileWidth = tileWidth

            for (index, running) in apps.enumerated() {
                let appName = running.localizedName ?? running.bundleIdentifier ?? "Application"
                let tile = NSView(frame: NSRect(
                    x: CGFloat(index) * tileStep, y: 0, width: tileWidth, height: tileHeight))
                styleTile(tile, selected: index == selected, palette: palette, opaqueUnselected: false)

                let icon = NSImageView(frame: NSRect(x: (tileWidth - 52) / 2, y: 32, width: 52, height: 52))
                icon.imageScaling = .scaleProportionallyUpOrDown
                icon.image = running.icon ?? NSImage(named: NSImage.applicationIconName)
                tile.addSubview(icon)

                let titleLabel = label(
                    appName,
                    frame: NSRect(x: 6, y: 10, width: tileWidth - 12, height: 16),
                    font: .systemFont(ofSize: 11.5, weight: index == selected ? .semibold : .medium),
                    color: palette.foreground,
                    alignment: .center
                )
                tile.addSubview(titleLabel)

                button(on: tile, label: appName) { pickApp(index) }
                iconsRow.addSubview(tile)
                renderedTiles.append(RenderedTile(view: tile, iconLabel: titleLabel))
            }
        }

        let clampedSize = NSSize(
            width: min(frameSize.width, max(1, floor(visible.width))),
            height: min(frameSize.height, max(1, floor(visible.height)))
        )
        let originX = max(
            visible.minX,
            min(visible.maxX - clampedSize.width, (visible.midX - clampedSize.width / 2).rounded())
        )
        let originY = max(
            visible.minY,
            min(visible.maxY - clampedSize.height, (visible.midY - clampedSize.height / 2).rounded())
        )
        let frame = NSRect(origin: NSPoint(x: originX, y: originY), size: clampedSize)
        content.frame = NSRect(origin: .zero, size: clampedSize)
        let surface = makeTraySurface(
            frame: NSRect(origin: .zero, size: clampedSize),
            content: content,
            palette: palette
        )
        panel.setFrame(frame, display: false)
        panel.contentView = surface
        panel.invalidateShadow()

        if let row = primaryRowView {
            rendered = RenderedLayout(
                appPids: appPids,
                windowIds: windowIds,
                pictures: pictures,
                darkAppearance: darkAppearance,
                reduceTransparency: reduceTransparency,
                hasSubStrip: showSubStrip,
                palette: palette,
                tiles: renderedTiles,
                row: row,
                viewportWidth: primaryViewportWidth,
                rowWidth: primaryRowTotalWidth,
                tileStep: primaryTileStep,
                tileWidth: primaryTileWidth,
                selected: selected
            )
        }

        guard let sources, !previewTargets.isEmpty else {
            panel.orderFrontRegardless()
            return
        }

        // Reopen immediately from cache. On a cold open, stage the first frame
        // offscreen. A slow capture must neither block input nor flash a large icon.
        let missing = previewTargets.filter { $0.imageView.image == nil }
        var pending = Set<UInt32>()
        for slot in missing {
            slot.placeholder.isHidden = true
            let frame = slot.imageView.convert(slot.imageView.bounds, to: content)
            if content.bounds.intersects(frame) { pending.insert(slot.window.id) }
        }
        if pending.isEmpty {
            panel.orderFrontRegardless()
        } else if !panel.isVisible {
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(120)) { [weak self] in
                guard let self, self.renderGeneration == generation, !self.panel.isVisible else { return }
                self.panel.orderFrontRegardless()
            }
        }
        capture = Task { @MainActor [weak self] in
            let content = await sources.value
            guard let self, !Task.isCancelled, self.renderGeneration == generation else { return }
            if let content {
                await self.loadPreviews(previewTargets, sources: content, backingScale: backingScale,
                                        generation: generation, pending: pending)
            }
            guard !Task.isCancelled, self.renderGeneration == generation else { return }
            for slot in missing where slot.imageView.image == nil { slot.placeholder.isHidden = false }
            if !self.panel.isVisible { self.panel.orderFrontRegardless() }
        }
    }

    private func makeTraySurface(frame: NSRect, content: NSView, palette: SwitcherPalette) -> NSView {
        if NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency {
            content.wantsLayer = true
            content.layer?.cornerRadius = Self.trayCornerRadius
            content.layer?.masksToBounds = true
            content.layer?.backgroundColor = palette.surfaceOpaque.cgColor
            content.layer?.borderColor = palette.border.cgColor
            content.layer?.borderWidth = 1
            return content
        }

        #if compiler(>=6.2)
        if NSClassFromString("NSGlassEffectView") != nil {
            let glass = NSGlassEffectView(frame: frame)
            glass.cornerRadius = Self.trayCornerRadius
            glass.style = .regular
            glass.tintColor = palette.surfaceGlass
            content.wantsLayer = true
            content.layer?.cornerRadius = Self.trayCornerRadius
            content.layer?.masksToBounds = true
            content.layer?.borderColor = palette.border.cgColor
            content.layer?.borderWidth = 1
            glass.contentView = content
            return glass
        }
        #endif

        let effect = NSVisualEffectView(frame: frame)
        effect.material = .hudWindow
        effect.blendingMode = .behindWindow
        effect.state = .active
        effect.wantsLayer = true
        effect.layer?.cornerRadius = Self.trayCornerRadius
        effect.layer?.masksToBounds = true
        effect.layer?.borderColor = palette.border.cgColor
        effect.layer?.borderWidth = 1
        effect.addSubview(content)
        return effect
    }

    private func styleTile(_ tile: NSView, selected: Bool, palette: SwitcherPalette, opaqueUnselected: Bool) {
        tile.wantsLayer = true
        tile.layer?.cornerRadius = Self.cardCornerRadius
        if selected {
            tile.layer?.backgroundColor = palette.amberTint.cgColor
            tile.layer?.borderColor = palette.amber.cgColor
            tile.layer?.borderWidth = Self.focusBorderWidth
        } else if opaqueUnselected {
            tile.layer?.backgroundColor = palette.card.cgColor
            tile.layer?.borderColor = palette.divider.cgColor
            tile.layer?.borderWidth = 1
        } else {
            tile.layer?.backgroundColor = NSColor.clear.cgColor
            tile.layer?.borderWidth = 0
        }
    }

    private func makeThumbnailContainer(
        frame: NSRect, cornerRadius: CGFloat, icon: NSImage?, iconSize: CGFloat,
        cachedImage: NSImage?, palette: SwitcherPalette
    ) -> (container: NSView, imageView: NSImageView, placeholder: NSImageView) {
        let container = NSView(frame: frame)
        container.wantsLayer = true
        container.layer?.cornerRadius = cornerRadius
        container.layer?.masksToBounds = true

        let placeholder = NSImageView(frame: NSRect(
            x: ((frame.width - iconSize) / 2).rounded(),
            y: ((frame.height - iconSize) / 2).rounded(),
            width: iconSize,
            height: iconSize
        ))
        placeholder.imageScaling = .scaleProportionallyUpOrDown
        placeholder.image = icon
        placeholder.isHidden = cachedImage != nil
        container.addSubview(placeholder)

        let imageView = NSImageView(frame: container.bounds)
        imageView.wantsLayer = true
        imageView.layer?.backgroundColor = palette.thumbBackdrop.cgColor
        imageView.imageScaling = .scaleProportionallyUpOrDown
        imageView.image = cachedImage
        imageView.isHidden = cachedImage == nil
        container.addSubview(imageView)

        return (container, imageView, placeholder)
    }

    @MainActor
    private func loadPreviews(_ slots: [PreviewSlot], sources: SCShareableContent,
                              backingScale: CGFloat, generation: UInt64, pending: Set<UInt32>) async {
        // Group duplicate slots by window ID (e.g. selected app's primary tile + sub-strip card).
        var orderedIDs: [UInt32] = []
        var grouped: [UInt32: [PreviewSlot]] = [:]
        for slot in slots {
            if grouped[slot.window.id] == nil { orderedIDs.append(slot.window.id) }
            grouped[slot.window.id, default: []].append(slot)
        }

        // Refresh even cached pictures so changes since the last switch appear.
        var jobs: [(id: UInt32, filter: SCContentFilter, config: SCStreamConfiguration)] = []
        jobs.reserveCapacity(orderedIDs.count)
        for id in orderedIDs {
            guard let targets = grouped[id], let primary = targets.first else { continue }
            guard let source = sources.windows.first(where: {
                $0.windowID == primary.window.id && $0.owningApplication?.processID == primary.window.pid
            }), source.frame.width > 0, source.frame.height > 0 else { continue }

            let maxW = targets.map(\.imageView.bounds.width).max() ?? primary.imageView.bounds.width
            let maxH = targets.map(\.imageView.bounds.height).max() ?? primary.imageView.bounds.height
            guard maxW > 0, maxH > 0 else { continue }
            let scale = backingScale * min(maxW / source.frame.width, maxH / source.frame.height)
            let filter = SCContentFilter(desktopIndependentWindow: source)
            let config = SCStreamConfiguration()
            config.width = max(1, Int((source.frame.width * scale).rounded()))
            config.height = max(1, Int((source.frame.height * scale).rounded()))
            config.ignoreShadowsSingleWindow = true
            config.showsCursor = false
            jobs.append((id: id, filter: filter, config: config))
        }

        // Don't wait for offscreen cards or refreshes of existing pictures.
        var pending = pending
        await withTaskGroup(of: (UInt32, CGImage?).self) { group in
            for job in jobs {
                group.addTask {
                    guard !Task.isCancelled else { return (job.id, nil) }
                    let cgImage = try? await SCScreenshotManager.captureImage(
                        contentFilter: job.filter, configuration: job.config)
                    return (job.id, cgImage)
                }
            }
            for await (id, cgImage) in group {
                guard !Task.isCancelled, renderGeneration == generation else {
                    group.cancelAll()
                    return
                }
                guard let cgImage, let targets = grouped[id], let primary = targets.first else { continue }
                let image = NSImage(
                    cgImage: cgImage,
                    size: NSSize(
                        width: CGFloat(cgImage.width) / backingScale,
                        height: CGFloat(cgImage.height) / backingScale
                    )
                )
                if previewCache.count < 48 || previewCache[id] != nil {
                    previewCache[id] = (primary.window.pid, image)
                }
                for slot in targets {
                    slot.imageView.image = image
                    slot.imageView.isHidden = false
                    slot.placeholder.isHidden = true
                    slot.showBadge?()
                }
                if pending.remove(id) != nil, pending.isEmpty, !panel.isVisible {
                    panel.orderFrontRegardless()
                }
            }
        }
    }

    private func strip(
        in parent: NSView, y: CGFloat, height: CGFloat, width: CGFloat,
        maxViewport: CGFloat, center: CGFloat
    ) -> NSView {
        let viewport = min(width, maxViewport)
        let scroll = NSScrollView(frame: NSRect(
            x: (parent.bounds.midX - viewport / 2).rounded(),
            y: y,
            width: viewport,
            height: height
        ))
        scroll.drawsBackground = false
        scroll.scrollerStyle = .overlay
        scroll.hasHorizontalScroller = width > viewport
        scroll.hasVerticalScroller = false
        scroll.verticalScrollElasticity = .none
        scroll.autohidesScrollers = true
        let row = NSView(frame: NSRect(x: 0, y: 0, width: width, height: height))
        scroll.documentView = row
        parent.addSubview(scroll)
        let maxScroll = max(0, width - viewport)
        row.scroll(NSPoint(x: min(maxScroll, max(0, center - viewport / 2)), y: 0))
        return row
    }

    private func label(
        _ text: String, frame: NSRect, font: NSFont, color: NSColor, alignment: NSTextAlignment
    ) -> NSTextField {
        let field = NSTextField(labelWithString: text)
        field.frame = frame
        field.alignment = alignment
        field.usesSingleLineMode = true
        field.lineBreakMode = .byTruncatingTail
        field.maximumNumberOfLines = 1
        field.cell?.truncatesLastVisibleLine = true
        field.font = font
        field.textColor = color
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
        button.sendAction(on: .leftMouseDown)
        tile.addSubview(button)
    }
}
