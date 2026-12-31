# Bip

A fast, native keyboard launcher and desktop utility built in Rust — no Electron, no browser engine.

Bip combines a fuzzy launcher, file search, natural-language calculator, clipboard history, per-app volume mixer, keep awake (with closed-lid mode), cleaning mode, visual `⌘Tab` app switcher, Dynamic Island, and hot-reloading TSX extensions into one lightweight app configured through plain TOML dotfiles.

macOS (Apple silicon, M1–M4) and Windows 11 (`M5`, excluding macOS-only Dynamic Island and `⌘Tab` App Switcher) are built on `main`. Linux Wayland (`M6`) is planned on the same Rust core.

## Screenshots

Rendered on macOS against a synthetic demo profile (`scripts/demo`, zero personal data).

<p align="center">
  <img src="docs/screenshots/palette.png" alt="Bip Home Palette with 5-lens strip, AI Limits remaining rings, and Keep Awake card" width="748" />
</p>

| Calculator & Recent History | Reversed 64/36 File Search |
| :---: | :---: |
| <img src="docs/screenshots/calculator.png" alt="Bip natural-language Calculator and Recent calculations" width="380" /> | <img src="docs/screenshots/files.png" alt="Bip File Search with 64/36 split and Quick Look preview" width="380" /> |

| Clipboard History Split View | Per-App Volume Mixer (up to 200% Boost) |
| :---: | :---: |
| <img src="docs/screenshots/clipboard.png" alt="Bip Clipboard History split view with color swatches and metadata" width="380" /> | <img src="docs/screenshots/mixer.png" alt="Bip per-app Volume Mixer with 100%/200% amber boost sliders" width="380" /> |

<p align="center">
  <img src="docs/screenshots/island.png" alt="Bip Dynamic Island with AI Limits, Dev Servers, and draggable File Shelf" width="620" />
</p>

## Highlights

The palette stays solid in light and dark mode. On macOS, the `⌘K` menu, expanded Island controls and App Switcher tray use Liquid Glass. Reduce Transparency makes them opaque.

AI Usage shows Codex and Antigravity quota as segmented dials in the palette and Dynamic Island. Hover to highlight a dial, then click anywhere on that provider to open its usage page.

| Area | What it does |
| --- | --- |
| **5-Lens Palette** | Switch across `All`, `Clipboard`, `Mixer`, `Files`, and `Servers` (`Tab` / `⇧Tab`) with learned ranking, in-app custom script commands & global hotkeys (**Settings → Hotkeys**), quicklinks, emoji, System Settings controls, and icon-driven `⌘K` actions |
| **File Search** | Typo-tolerant background index (`fff-search`) with reversed 64/36 split, Quick Look, and inline top hits from the 3rd character |
| **Calculator & Translate** | Pure Rust math, mixed bases, compound units, currency/crypto, pace, date math and time zones (`260k rmb to usd`, `5 ft 9 in to cm`, `25% off $120 split 3`, `today + 1 month + 3 days`), and on-device macOS translation |
| **Clipboard History** | Opt-in local SQLite history for text, links, colors, images (with Vision OCR), and files. Clipboard and Files render Markdown and show the contents of other text files. Enter in Clipboard pastes the original item into the previous app. |
| **Dynamic Island** | *(macOS only)* Solid-black notch panel with a unified `island.modules` tile grid combining built-ins (`servers`, draggable multi-file `shelf`) and warm-cached extension tiles (`ai-usage/limits` active by default, `amp/threads` one-click installable), plus inline volume/brightness HUD |
| **System Utilities** | Keep Awake (timers, power/display automation, optional closed-lid guard), per-app Core Audio mixer up to 200% boost, keyboard Cleaning Mode, and a `⌘Tab` App Switcher that returns to the previous window without rearranging the tray |
| **TSX Extensions & CLI** | Event-driven hot-reloading widgets (unified across launcher cards with direct edge-drag resizing in **Settings → Widgets** and Dynamic Island), commands, search providers, and background tasks (`~/.config/bip/extensions/` plus bundled `ai-usage` and optional `amp`), managed in **Settings → Extensions** (version, running/idle state, install from bundled/local/Git, verify, update, delete, inline settings, and `[access]` approval), plus a `bip` CLI over the local Unix socket |
| **Plain-Text Dotfiles** | Layered TOML configuration (`~/.config/bip/config.toml`, `theme.toml`) with live reload through symlinks and comment-preserving Settings writes |

## Architecture

One Rust kernel owns every stateful background service (hotkeys, clipboard capture, search index, keep-awake sessions, audio taps, updater, and storage) behind OS platform traits. On macOS, [NSH](https://nsh.dev) compiles TSX directly to native AppKit views in the same process; on Linux, the same kernel runs as a daemon for a [Quickshell](https://quickshell.org) QML front end.

```mermaid
flowchart TB
    subgraph mac["macOS · Shipped (M1–M4)"]
        UI["NSH Native UI (TSX → AppKit)"]
        EXT["Extensions & Widgets (Hot-Reload TSX)"]
        CLI["bip CLI"]
    end

    subgraph core["Shared Rust Core"]
        KERNEL["bip-core Kernel (Search, Hotkeys, Clipboard, Keep Awake, Audio, Updater)"]
        CALC["bip-calc (Pure Math, Units, FX, Time)"]
        PLAT["bip-platform (OS Trait Boundary)"]
        STORE[("SQLite + TOML Config")]
    end

    subgraph win["Windows 11 · Built (M5)"]
        WIN_UI["NSH Native UI (TSX → Win32 / Direct2D)"]
        WIN_PLAT["Windows Backend (Win32 / WASAPI / SMTC / Named Pipes)"]
    end

    subgraph lin["Linux Wayland · WIP (M6)"]
        LIN_UI["Quickshell UI (QML / Layer-Shell)"]
        LIN_PLAT["Linux Backend (Wayland / PipeWire)"]
    end

    UI <-->|"In-Process Bridge"| KERNEL
    EXT <-->|"@bip/api"| KERNEL
    CLI <-->|"Unix Socket"| KERNEL
    KERNEL --> CALC
    KERNEL --> STORE
    KERNEL --> PLAT
    PLAT --> MAC_PLAT["macOS Backend (AppKit, Carbon, Core Audio, SCK)"]

    WIN_UI <-->|"In-Process Bridge"| KERNEL
    PLAT --> WIN_PLAT
    LIN_UI -.->|"Unix Socket (Daemon)"| KERNEL
    PLAT -.-> LIN_PLAT

    classDef shipped stroke:#f59e0b,stroke-width:1.5px
    classDef coreNode stroke:#64748b,stroke-width:1.5px
    classDef wip fill:transparent,stroke:#71717a,stroke-width:1.5px,stroke-dasharray:5 5,color:#71717a

    class UI,EXT,CLI,MAC_PLAT,WIN_UI,WIN_PLAT shipped
    class KERNEL,CALC,PLAT,STORE coreNode
    class LIN_UI,LIN_PLAT wip
    style lin fill:transparent,stroke:#71717a,stroke-dasharray:5 5,color:#71717a
```

### Engineering & measured performance

- **Native stack:** Rust workspace (`bip-core`, `bip-platform`, `bip-calc`, `bip-cli`) + NSH [`0.12.0`](https://github.com/longbridge/nsh/releases/tag/v0.12.0) (TSX → AppKit or Win32/Direct2D) + `fff-search` + SQLite + TOML.
- **Measured benchmarks (`scripts/bench`, release build):** `0.049 ms` catalog fuzzy p95, `1.46 ms` 20k-file search p95, `0.062 ms` IPC p95, `0.0%` idle CPU, `123 MB` packaged idle RSS.
- **Verification (`scripts/prove`):** 22 automated checks — architectural boundary enforcement, `265` Rust unit/integration tests, and `86` UI tests across 17 suites.
- **Patched updates:** Ed25519-signed `.nshpkg` OTA UI patches and zstd delta whole-app archives, restoring Keep Awake and Volume Mixer state across restarts.

## Quick start (macOS)

Requires Rust and Xcode Command Line Tools on Apple silicon (macOS 26+). The first run fetches the pinned NSH SDK into `target/`.

```sh
# Run locally with an isolated dev profile (never touches installed config/data)
./scripts/nsh run

# Or try a pre-populated synthetic demo profile (zero personal data)
./scripts/demo

# Build a signed local Bip.app bundle (with the `bip` CLI helper and LaunchAgent)
BIP_SIGN_IDENTITY="Developer ID Application: …" ./scripts/package out
open out/Bip.app
```

On first launch, Bip's onboarding walks through setting your global shortcut and optional macOS permissions (Accessibility, Screen Recording, System Audio Recording, Clipboard History, Start at Login). Configuration lives in `~/.config/bip/config.toml`:

```toml
[hotkeys]
"cmd+space"   = "bip.toggle"
"cmd+shift+c" = "clipboard.history"
"alt+1"       = "app:com.apple.Safari"
"alt+2"       = "cmd:deploy" # script in ~/.config/bip/commands/

[files]
roots = ["~/Projects", "~/Documents"]
```

For fast local TSX iteration against an already-installed `~/Applications/Bip.app`, see `./scripts/local-patch` in [AGENTS.md](AGENTS.md#commands).

### Publishing from the release Mac

By default, a push only updates Git. Builds run locally on an Apple silicon Mac. The first release builds both native archives. Later UI-only releases reuse those archives when cached and add a signed OTA patch. Devices that missed a native release can still download the archive they need.

Installed copies with this updater check GitHub Releases every five minutes by default. **Ask** downloads an update and waits for you to restart. **Install** waits until Bip is idle. **Off** disables background checks. An explicit `updates.check_interval_hours` overrides the interval. A custom `updates.feed_url` overrides GitHub, including the local development feed.

`scripts/push-release` builds the committed `HEAD` without uploading. The first release and native changes require a Developer ID Application identity, the keys listed by `scripts/release-patch --help`, authenticated `gh`, Python 3, LLVM with LLD, `cargo-xwin` and the `x86_64-pc-windows-msvc` Rust target. Review the [Microsoft license](https://go.microsoft.com/fwlink/?LinkId=2086102) before using `cargo-xwin`. The Windows output is a portable x64 update ZIP, without an installer or Authenticode signature. Apple notarization is separate.

Inspect the dry run in `target/push-release/dry-run/<tag>/`. It contains the macOS arm64 `.tar.gz`, Windows x64 `.zip`, `.nshpkg`, `latest.json` and `latest.json.sig`. A dry run never publishes or enables the hook.

To opt into **automatic public releases**, copy `scripts/push-release` to `.git/hooks/reference-transaction` on the release Mac only, preserving executable permissions. Do this only if the hook is unused. Refresh the copy when the publisher changes. Remove it to stop publishing.

The hook queues a background build after a successful push to `origin/main` from that checkout. It requires Git's default remote-tracking refs and reflogs. Fetches, other branches and failed pushes do nothing. Check `target/push-release/publish.log` for results and GitHub for leftover drafts before retrying with `scripts/push-release --publish origin/main`.

## Quick start (Windows 11)

The palette and Settings are independent windows. Shortcuts bring the palette forward, even when it is already open. The palette hides before opening, copying, pasting or running a result. Reopening starts with an empty search. If the action fails or needs input, Bip brings the palette back. Previews and Paste and Keep Open leave it visible. Windows starts `silent` commands without waiting for exit or applying a timeout. Use `hud` or `output` for exit errors and timeouts.

Requires Rust, Visual Studio C++ Build Tools + Windows 11 SDK, and Zig (`mise install` reads `mise.toml`). The first run fetches the pinned NSH Windows SDK into `target/`.

```powershell
# Run locally with an isolated dev profile (never touches %APPDATA%\bip)
pwsh -NoProfile -File .\scripts\nsh.ps1 run

# Package a standalone Windows build, portable .zip archive, and Inno Setup installer
# (requires Inno Setup 6: winget install --exact --id JRSoftware.InnoSetup)
pwsh -NoProfile -File .\scripts\package.ps1 -Installer -Archive -Force -OutDir out
```

`scripts/package.ps1 -Installer` produces `out\Bip\`, `out\Bip-<version>-windows-<arch>.zip`, and `out\Bip-<version>-windows-<arch>-setup.exe` (per-user install into `%LOCALAPPDATA%\Programs\Bip` with Start Menu shortcut, `bip://` URL scheme registration, optional `bip` CLI on `PATH`, optional Start at Login, and optional Authenticode signing via `BIP_SIGN_CERT` / `BIP_SIGN_THUMBPRINT`).

## Platform status

| Platform | Status | UI / Backend |
| --- | --- | --- |
| **macOS (Apple silicon)** | Shipped (`M1`–`M4`) | NSH (`TSX → AppKit`), Carbon hotkeys, Core Audio taps, ScreenCaptureKit, Dynamic Island |
| **Windows 11** | Built (`M5`) | NSH (`TSX → Win32/Direct2D`), `RegisterHotKey`, Named Pipe IPC, `Shell:AppsFolder`, WASAPI per-app mixer (0–100%), WinRT SMTC, Credential Manager, `WH_KEYBOARD_LL` cleaning mode, `PowerCreateRequest` Keep Awake (`supportsIsland = false`, `supportsSwitcher = false`) |
| **Linux (Wayland)** | Deferred (`M6`) | `bip` Rust daemon + Quickshell QML layer-shell (planned after Windows ships) |

## Docs & Credits

- [docs/DESIGN.md](docs/DESIGN.md) — full architecture, feature specifications, and design decisions.
- [TODO.md](TODO.md) — milestone checklist, remaining macOS hardware/VM checks, and Windows/Linux roadmap.
- [extensions/README.md](extensions/README.md) — writing hot-reloading `@bip/api` widgets, actions, and search providers.
- [AGENTS.md](AGENTS.md) — repository boundaries, testing rules, and local dev/patch commands.

Inspired by [Tinycast](https://github.com/abue-ammar/tinycast), [Vorssaint](https://github.com/vorssaint/vorssaint-utils), FinderTab, [Raycast](https://www.raycast.com), and [Nex](https://github.com/huacnlee/nex) — written from scratch in Rust/TSX under the [MIT License](LICENSE).
