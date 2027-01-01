# Bip

Bip is a native keyboard launcher for macOS and Windows. Press one shortcut to launch apps, find files, paste from clipboard history, adjust per-app volume or stop a local server.

**[Download Bip](https://github.com/frixaco/bip/releases/latest)** · [First steps](#first-steps) · [Configuration](#configuration) · [Extensions](extensions/README.md) · [Build from source](#build-from-source)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/palette-light.png">
    <img src="docs/screenshots/palette.png" width="748" alt="Bip’s five tabs, Codex and Antigravity quota dials, Keep Awake timer and suggested actions">
  </picture>
</p>

## Install

Choose the archive for your computer under **Assets** on the [latest release](https://github.com/frixaco/bip/releases/latest). The `.nshpkg`, `.patch` and `latest.json` files are for Bip’s updater.

| System | Archive | How to open Bip |
| --- | --- | --- |
| macOS 26 or later, Apple silicon | `Bip-…-macos-aarch64.tar.gz` | Extract the archive, move `Bip.app` to Applications and open it. |
| Windows 11, x64 | `Bip-…-windows-x86_64.zip` | Extract the entire `Bip` folder and run `Bip.exe` inside it. Keep the folder together. |

The Mac build has a Developer ID signature but isn’t automatically notarized. The portable Windows build has no Authenticode signature. Your OS may show a warning on first launch. Linux support is [planned](TODO.md).

## First steps

1. Choose a **Global Shortcut** on the welcome screen. Bip suggests `⌘Space` on Mac or `Alt+Space` on Windows. If Spotlight uses `⌘Space`, turn off that shortcut first or record a different one in Bip.
2. Open the palette and type an app name. You can also type `5 ft 9 in to cm` to see **175.26 cm** inline, or `gh rust async` and press Enter to search GitHub.
3. Press `Tab` or `Shift+Tab` to switch tabs. Use `↑` and `↓` to select a result, `Enter` for its main action and `⌘K` (Windows: `Ctrl+K`) for more actions. Click **?** for the shortcut list.

Open **Settings** with `⌘,` on Mac or `Ctrl+,` on Windows. You can change your shortcut under **Hotkeys**, add a script command or give a frequently used app a short alias.

| Tab | What you can do |
| --- | --- |
| All | Launch apps, run commands, open system settings, find emoji, convert units and currencies, and calculate dates or time zones. |
| Clipboard | Search text, links, colors, images and files. Press Enter to paste the original item into the previous app. |
| Mixer | Mute or adjust one app without changing the others. macOS supports boost up to 200%. Windows uses the system’s 0–100% range. |
| Files | Search the folders you choose and preview the result. By default, Enter shows it in Finder or Explorer. `⌘Enter` or `Ctrl+Enter` opens it. |
| Servers | Find a local server by name or port, open it in your browser or stop it after confirmation. |

Try `1 second to microseconds`, `1 cup to mL` or `100 Mbps to MB/s` in **All**. The [calculator](docs/DESIGN.md#calculator-and-conversions-answer-in-the-first-row) distinguishes bits (`b`) from bytes (`B`) and decimal sizes (`1 KB` = 1,000 bytes) from binary sizes (`1 KiB` = 1,024 bytes).

<details>
<summary>See the calculator, file search, clipboard and mixer with sample data</summary>

| Calculator | File search |
| :---: | :---: |
| <img src="docs/screenshots/calculator.png" width="374" alt="Kilometers converted to miles above recent calculations"> | <img src="docs/screenshots/files.png" width="374" alt="File results with a Markdown preview and Quick Look"> |
| **Clipboard history** | **Volume mixer** |
| <img src="docs/screenshots/clipboard.png" width="374" alt="A pinned color swatch and its source app"> | <img src="docs/screenshots/mixer.png" width="374" alt="Per-app volume, with one app boosted and another muted"> |

</details>

## Widgets and desktop tools

With the search field empty, **AI Usage** shows how much Codex and Antigravity quota you have left and when it resets. Sign in to the `codex` or `agy` command-line tool to see its limits. Click either dial to open the provider’s usage page. Rearrange, resize or hide cards in **Settings → Widgets**.

Use **Keep Awake** to prevent sleep during a download or presentation. Pick a duration, extend a running timer or automate sessions based on power, displays or running apps. **Cleaning Mode** temporarily locks the keyboard. Press `Esc` five times in a row to unlock it.

On macOS, enable **Dynamic Island** in Settings to see quota, servers and activities at the top of the display. Drop files on the Island, then drag one file or the whole stack into another app. With the optional **App Switcher** enabled, `⌘Tab` shows your current window first and highlights the previous app to its right. Window previews refresh in place. Quick Look and on-device translation are also Mac-only.

<p align="center">
  <img src="docs/screenshots/island.png" width="620" alt="Expanded Dynamic Island with a build in progress, AI quotas, local server controls and three sample files on the shelf">
</p>

## Privacy and updates

- File search starts with **no folders**. Add the folders you want Bip to index in **Settings → Files**.
- Clipboard history is **off by default**. When enabled, Bip stores history locally without its own encryption. History stays until you delete it unless you choose a retention period in **Settings → Clipboard**. Pinned items don’t expire.
- On Mac, Accessibility enables pasting, Cleaning Mode, media keys and the App Switcher. Screen Recording enables window previews. System Audio Recording enables per-app volume control. You can skip these during setup and grant them later in **Settings → Permissions**.
- Bip checks for signed updates every five minutes by default. In **Settings → General**, **Ask** downloads an update and waits for you to restart, **Install** restarts when Bip is idle and **Off** disables background checks.

## Configuration

You can edit the same TOML files that Bip uses for Settings. Bip reloads changes on save and preserves comments. The config folder is `~/.config/bip/` on macOS and `%APPDATA%\bip\` on Windows.

For example, this `config.toml` opens Bip with `Ctrl+Alt+Space`, indexes one folder and adds a `docs` shortcut. Type `docs Vec` to search the Rust standard library.

```toml
[hotkeys]
"ctrl+alt+space" = "bip.toggle"

[files]
roots = ["~/Projects"]

[quicklinks]
docs = "https://doc.rust-lang.org/std/?search={query}"
```

Share `config.toml` across machines and put overrides in `config.d/*.toml`, `os/macos.toml` or `os/windows.toml`, then `hosts/<hostname>.toml`. Later files win. Use `theme.toml` for colors, `commands/` for scripts and `extensions/` for local extensions.

### Command line and extensions

The `bip` CLI lives in `Bip.app/Contents/Helpers/` on Mac and `Bip\bin\` on Windows. Add that directory to your `PATH`. You can check your configuration offline or control a running Bip from a terminal:

```sh
bip config check
bip search "System Settings"
bip servers list
bip keep-awake 30m
bip keep-awake stop
```

Open **Settings → Extensions** to install the bundled **Amp** extension, a local folder or a Git repository. Review the access a third-party extension requests before approving it. Changes to its access request require approval again.

Run `bip ext new my-widget` to start a [TSX extension](extensions/README.md). Save your code to reload it in place. Extensions can add commands, widgets, search results and background tasks through [`@bip/api`](packages/api/index.tsx).

## Build from source

Bip’s Rust core keeps hotkeys, clipboard capture and audio running while the UI reloads. [NSH](https://github.com/longbridge/nsh/releases/tag/v0.12.0) renders TSX as native views without Electron.

Install Rust and the Zig version in [mise.toml](mise.toml) (`mise install`). The repository scripts fetch the pinned NSH SDK into `target/`. Development runs use `target/dev-profile/` unless you override `BIP_CONFIG_DIR` or `BIP_DATA_DIR`.

### macOS

Install Xcode Command Line Tools on an Apple silicon Mac. Run these from the repository root:

```sh
./scripts/nsh run       # Start with the development profile
./scripts/demo          # Alternatively, use sample files, commands and quicklinks
./scripts/prove         # Run the Rust, UI, boundary and extension checks
./scripts/package out   # Build out/Bip.app with the CLI and login agent
```

Packaging signs ad hoc unless you set `BIP_SIGN_IDENTITY`. Choose an output folder without an existing `Bip.app`. See [development commands](AGENTS.md#commands) for local UI patches.

### Windows 11

Install PowerShell 7, Visual Studio C++ Build Tools and the Windows 11 SDK. Use an MSVC Rust toolchain.

```powershell
pwsh -NoProfile -File .\scripts\nsh.ps1 run
pwsh -NoProfile -File .\scripts\package.ps1 -Archive -OutDir out
```

Add `-Installer` to the packaging command to build a per-user installer with Inno Setup 6. Set `BIP_SIGN_THUMBPRINT` or `BIP_SIGN_CERT` to sign the Windows build.

<details>
<summary>Maintainers: build and publish releases from a Mac</summary>

[scripts/push-release](scripts/push-release) targets `frixaco/bip`. It builds committed `HEAD` without publishing by default. It skips documentation-only changes. A native build produces both archives. UI-only builds can reuse cached archives and ship a signed `.nshpkg` so older installations can still get the native app they need.

Use an Apple silicon Mac with authenticated `gh`, Python 3 and the signing keys listed by `scripts/release-patch --help`. Native releases also require a Developer ID Application identity, LLVM with LLD, `cargo-xwin` and the `x86_64-pc-windows-msvc` Rust target. Review the [Microsoft license](https://go.microsoft.com/fwlink/?LinkId=2086102) before using `cargo-xwin`.

Run `./scripts/push-release` and inspect `target/push-release/dry-run/<tag>/`. It contains both archives, the UI package, `latest.json`, `latest.json.sig` and any available delta patches. To publish manually, run `./scripts/push-release --publish origin/main`. The publisher checks that the revision still matches GitHub’s `main` before making the release public.

To opt into **automatic public releases**, copy `scripts/push-release` to `.git/hooks/reference-transaction` on the release Mac only. Preserve executable permissions and don’t overwrite an existing hook. Refresh the copy when the script changes. Remove that copy to opt out.

The hook uses Git’s default remote-tracking refs and reflogs to recognize a successful push to `origin/main`. It queues a background release. Check `target/push-release/publish.log` and GitHub drafts before retrying.

</details>

## Project

[Design and architecture](docs/DESIGN.md) · [Roadmap and verification](TODO.md) · [Extension guide](extensions/README.md) · [MIT license](LICENSE)

Inspired by [Tinycast](https://github.com/abue-ammar/tinycast), [Vorssaint](https://github.com/vorssaint/vorssaint-utils), FinderTab, [Raycast](https://www.raycast.com) and [Nex](https://github.com/huacnlee/nex).
