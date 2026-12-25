# Bip

Bip is a personal tool. I build it for my own daily use first and publish it so anyone can use it the same way. The closest equivalents are Vorssaint and Tinycast, I guess; Bip brings the parts of them I rely on into one app plus more.

It is a keyboard launcher and desktop utility for macOS, Windows and Linux. You open it with a hotkey and type a few letters to launch an app, find a file, do some math, paste from clipboard history or run one of your scripts. Around the launcher it brings the small tools people (mostly, devs) usually install one by one: keep awake, a per-app volume mixer, cleaning mode, an app switcher and a dynamic island. You extend it with widgets written in TSX that change on screen as you save the file.

`main` ships the complete macOS Apple silicon kernel (M1–M4) with the locked **V5 Clean Pass** visual system (`UI-01`–`UI-08`), first-run onboarding & live permission checks, first-party `@bip/api` extensions (`ai-usage`, `amp`), NSH 0.11 signed OTA patched updates, and `scripts/prove` (22 checks: 261 Rust + 84 UI tests) / `scripts/bench` verification. See [TODO.md](TODO.md) for remaining hardware/VM checks and Windows/Linux milestones.

## Screenshots

All screenshots below are rendered on macOS with a synthetic demo profile (`scripts/demo`) containing zero personal data.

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

## Build and run on macOS

With Rust and Xcode Command Line Tools installed, run `scripts/nsh run`. The first run downloads the pinned NSH 0.11.0 SDK into `target/`. For a local signed app with the `bip` command and optional login agent, run `scripts/package out` in the repository root, then `open "out/Bip.app"`. Pick a fresh output folder for each build and run one copy at a time.

For the same signing identity across local builds, set `BIP_SIGN_IDENTITY` to the name or fingerprint of your Developer ID Application certificate when running `scripts/package`. The script signs the helper and app locally, without requesting a timestamp or notarization.

### Local patched updates (TSX/UI changes)

To push TSX/UI changes straight into an already-installed `~/Applications/Bip.app` without rebuilding Rust or resetting macOS permissions:

1. Point `~/.config/bip/config.toml` at the loopback feed (remove `feed_url` later to use GitHub Releases):
   ```toml
   [updates]
   mode = "ask" # or "install" to auto-apply quietly when the palette is hidden
   feed_url = "http://127.0.0.1:4199/latest.json"
   ```
2. After editing TSX/styles, run `./scripts/local-patch`. It builds a signed `.nshpkg` + zstd delta `.nshpatch`, serves `target/local-updates/` on `127.0.0.1:4199`, and nudges the running `Bip.app` over its socket (opening Bip also checks automatically when `feed_url` is loopback).
3. Click **Restart to Update** in the Palette, Tray menu, or **Settings → General** (or let `mode = "install"` restart quietly). Run `./scripts/local-patch --stop` to stop the local HTTP server.

Rust/Swift changes still require rebuilding with `BIP_SIGN_IDENTITY="…" ./scripts/package out` (using the same Developer ID Team ID keeps macOS permissions intact).

Bind `bip.toggle` in **Settings → Hotkeys** (or `[hotkeys]` in `~/.config/bip/config.toml`) to toggle the palette with any global shortcut. On first launch, Bip opens a clean onboarding window to configure your shortcut, macOS permissions (Accessibility, Screen Recording, System Audio Recording, Clipboard History), and Start at Login — all of which remain accessible in **Settings → Permissions**. Switch between the 5 palette lenses (`All`, `Clipboard`, `Mixer`, `Files`, `Servers`) with `Tab` / `⇧Tab` or by clicking the strip directly below the search bar. Type an app or System Settings pane, use ↑ and ↓ to select it, and press Return to open it. ⌘K searches the selected row’s actions. ⌘F toggles a favorite. Escape clears the text before it dismisses the window. Search for `Quit Bip` to exit.

Try a control name like `low power mode` or `screen saver`. Bip shows the matching control beside its System Settings pane when macOS supplies that title. Return opens the pane. Type `lock screen settings` to open the pane instead of locking the Mac. For Bip's own preferences, try `Widget Settings`, `File Search Settings` or `Clipboard Settings`.

Press ⌘, for Bip Settings. Drag the header or empty sidebar space to move it. Settings remembers its position. To move the palette, drag the top bar or empty space on the lens strip.

Try `10kg + 500g`, `5pm london in sf`, `gh liquid glass`, `Search Emoji` or `Manage Hotkeys`.

Try `15% tip on $8` for the total or `25% off $75 split 3` for each person's share. Bip also understands `7 min/mile to min/km`, `c4 to hz` and `weeks left in this year`. To translate with installed Mac languages, type `今は今 in english` or `"good night" into french`. Return copies the answer and ⌘Return pastes it.

With a widget selected, use ⌘K to resize it, move it or hide all widgets. To restore the same layout, clear the search field and choose **Show All Widgets** from ⌘K.

Turn on **Read AI limits** in Widgets to see Codex and Antigravity side by side. Sign in to `codex` and `agy` first. The circular rings show remaining quota, including Antigravity's five-hour and weekly Gemini limits, cached on disk and refreshed in the background so the rings are ready the instant you reveal Bip. Press ⌘1 for Codex or ⌘2 for Antigravity while the card is visible.

Widgets and search providers in your [own extension](extensions/README.md#share-code-between-entries) can import shared files and ES modules installed in that extension's folder. Extensions requesting `[access]` (`exec`, `net`, `secrets`, `inherit_permissions`) require one-time approval in **Manage Extensions**.

Put executable scripts in `~/.config/bip/commands/`. Give each a `# bip.title = My Command` header. Use `# bip.argument = Project` to ask for a value, and `# bip.mode = output` for live output or `# bip.mode = hud` to show just the last line. The default is silent.

In File Search, add Home or enter individual folder paths. From the third character, up to five files and folders appear below apps. Open `Search Files` for a longer list and a preview. Return reveals the item in Finder, ⌘Return opens it, and ⇧⌘. toggles hidden items for this search. You can also edit `~/.config/bip/config.toml` while Bip runs:

```toml
[files]
roots = ["~/Projects", "~/Documents"]
enter = "open" # swap Return and ⌘Return
```

The first search builds a filename index in the background. Later searches use a saved snapshot and follow changes on disk. The scanner skips app packages, photo libraries, caches and `node_modules`. macOS may restrict which folders it can see. `BIP_CONFIG_DIR` and `BIP_DATA_DIR` override the config and local data folders. Either override disables login registration.

For media keys, put the signed **Bip.app** in `~/Applications` before opening it. In Bip, press ⌘, and select **Dynamic Island**. Turn on **Show Dynamic Island** and **Volume and brightness keys**.

Bip releases the keys when Vorssaint starts and shows **Paused** beside the switch. To use Bip's controls again, wait until you can safely end any active session, quit Vorssaint and click **Check Again**. If Bip shows **Open Settings**, click it to open **System & App Protection Override** on macOS 27.3 or later, or **Accessibility** on older versions.

On macOS 27.3, click **+**, search **This Mac** for **Bip**, and double-click the app icon. If the filename is grey or several builds appear, **Show Bip in Finder** in Bip Settings reveals the running copy. Review [what full control allows](https://support.apple.com/en-us/149699) before choosing **Override System Protections**. **Choose Apps** grants limited access, which leaves the keys with macOS. Bip checks for approval automatically. An ad hoc rebuild can invalidate an earlier grant.

Restart, Shut Down, Log Out, Empty Trash and Quit All Applications ask for confirmation, including from a hotkey. Escape cancels. If you set `[actions].confirm`, your list replaces the defaults. Test these actions only in a disposable macOS VM.

Type `keep awake 2h`, `keep awake until 18:30`, `keep awake extend 30m` or `Stop Keep Awake`. The packaged command supports the same controls, for example `bip keep-awake status`. In **Keep Awake Settings**, automatic sessions start on power or an external display by default. Stopping one suppresses it until the conditions clear. When a manual timer expires, automatic conditions can keep the Mac awake. Timed sessions show their countdown in the menu bar; automatic sessions show only a minimal monochrome icon (and nothing when off). If you already have a custom widget layout, add **Keep Awake** in **Widgets**.

Ordinary sessions need no administrator access. **Set Up…** for closed-lid mode installs a per-user sudoers rule for the two `pmset disablesleep` commands. An alternate config or data directory disables setup.

Look for **Active now** beside **Keep awake with the lid closed** before closing the lid. The switch alone means the mode is available for sessions. After a crash, Bip restores sleep and leaves closed-lid mode off until you start a session yourself or choose **Enable Again…**.

Clipboard history, the island, provider connections, headphone automation and login are opt-in. Quit competing utilities before using their features. Automatic updates use NSH 0.11 patched updates from GitHub Releases (`frixaco/bip`): signed OTA `.nshpkg` code patches apply first without replacing the signed app shell, falling back to zstd delta whole-app archives when native/runtime code changes, with Keep Awake and Volume Mixer state restored across restarts. Use `scripts/release-patch` to sign `.nshpkg` patches, delta patches, and `latest.json`.

Quit FinderTab and enable **Settings → App Switcher → Use ⌘Tab**. Full Accessibility is required. Screen Recording is optional: without it Bip shows icons and titles. Hold ⌘ and use Tab, Shift-Tab or arrows to choose an app. Release ⌘ or press Return to switch, Escape to cancel, or click a window picture to focus it. Extension access to window titles and focus is off by default and granted separately on this page.

## Features

These are the planned milestones for Bip across all platforms.

| Feature | What you get | Milestone |
| --- | --- | --- |
| Launcher | Apps, script commands, system settings, system actions, quicklinks and emoji in one ranked list that learns what you pick | M1, M2 |
| Actions | ⌘K lists everything you can do with the selected row, with icons for common actions and red destructive actions at the bottom | M1 |
| Global hotkeys | Any key opens an app, a script or a command. An app's key shows the app, hides it when it is in front and launches it when it is not running | M1 |
| Clipboard history | Text, links, colors, images and files, with search and its own hotkey. Enter pastes into the app you came from | M1 |
| Plain-text configuration | Every setting is TOML in `~/.config/bip`, so it lives in your dotfiles | M1 |
| File search | Typo-tolerant search across your home folder | M2 |
| Calculator | Math, units, currencies, dates and time zones, typed the way you would say them: `120 usd in eur`, `days till 9 april`, `5pm london in sf` | M2 |
| Extensions and widgets | Written in TSX, reloaded when you save. An extension can draw any UI and reaches the machine through an API that checks what its manifest asked for | M3 |
| Dynamic island | Solid-black 2-row notch island with remaining AI limits, scrollable dev servers, full-width draggable file shelf, and inline volume/brightness HUD | M3, M4 |
| Keep awake | Timed sessions, sessions that start on power or with an external display, and a mode that keeps going with the lid closed | M4 |
| Cleaning mode | Locks the keyboard while you wipe it | M4 |
| Volume mixer | A volume slider for each app | M4 |
| App switcher | On the Mac, ⌘Tab with pictures of each app's windows, without the apps that have no window | M4 |

Configuration is meant to be read and edited by hand:

```toml
[hotkeys]
"cmd+space"   = "bip.toggle"
"cmd+shift+c" = "clipboard.history"
"alt+1"       = "app:com.apple.Safari"
"alt+2"       = "cmd:deploy"          # a script in ~/.config/bip/commands
```

## Platform support

| | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Supported | macOS 26 and later | Windows 11 | Wayland compositors with layer-shell: Hyprland and Omarchy first, then KDE, Sway, niri and COSMIC |
| Arrives | first, M1 to M4 | M5 | M6 |
| Not supported | | | GNOME, which has no layer-shell. X11 is untested |

Most features work on all three systems. These differ:

- Hover over the notch for a quarter second to see the island. It leaves the menu bar clear when you move away. Displays without a notch use a small top-center handle during activity.
- Volume can be boosted above 100% on macOS and Linux, not on Windows.
- The app switcher is for the Mac only.
- On Linux, global hotkeys, clipboard capture and cleaning mode depend on what the compositor allows.
- On Linux, extensions are written in QML, separately from their TSX, and nothing limits what they can reach.

The [feature table in the design](docs/DESIGN.md#what-bip-does-and-what-it-replaces) has the full picture for each system.

## Scope

For now bip is a launcher with a fixed set of built-in tools and an extension API for the rest. These are out of scope:

- AI chat, dictation and cloud sync.
- An extension store. Yours are folders in your own configuration, and AI Usage and Amp come with bip.
- Running Raycast extensions.
- The Mac App Store, because several features use macOS calls that Apple does not document.

Snippet expansion and window management are possible later, after M4.

## Tech stack

- **Rust kernel.** It owns everything that must not stop: hotkeys, clipboard capture, search, keep-awake sessions, audio and storage. The UI can reload at any time without the kernel noticing.
- **[NSH](https://nsh.dev) on macOS and Windows.** The UI is TSX that NSH turns into the system's own views, with a small JavaScript engine compiled in. There is no browser engine and no Electron. The kernel and the UI share one process.
- **[Quickshell](https://quickshell.org) on Linux.** The UI is QML, and it talks to the kernel, which runs as a daemon, over a local socket.
- **[fff](https://github.com/dmtrKovalenko/fff)** for file search, SQLite for clipboard history and usage ranking, and TOML for configuration.
- **A `bip` command** that drives the running app over the same socket, so scripts and agents can use it: `bip run <command>`, `bip keep-awake 1h`, `bip island push`.

## Roadmap

The full macOS M1–M4 feature set and V5 Clean Pass UI (`UI-01`–`UI-08`) are implemented on `main` (verified by `scripts/prove` and `scripts/bench`). Next up are live hardware/VM verification (`G-4`, `M1-42`, `M4-34`), notarized release publishing (`M2-40`), daily-driver cutover (`M4-58`), then porting to Windows (`M5`) and Linux (`M6`). See [TODO.md](TODO.md) for the full task list.

Once the whole design is built, I plan to keep extending bip into a broader all-in-one tool.

## Contributing

The most useful help right now is to read the [design](docs/DESIGN.md) and open an issue where it is wrong, unclear, or would not work on your setup. That goes most of all for Windows and Linux, whose sections are written from reading and not from a test. Bip follows my own needs first, so not every request will fit, but ideas are welcome.

A few rules to know before you write code:

- The design comes first. A change in behavior goes into `docs/DESIGN.md` in the same pull request as the code.
- Bip is MIT. Tinycast is AGPL-3.0 and Vorssaint is GPL-3.0-or-later, so do not copy or translate code or data tables from either. Features are written from the design and the [reference notes](docs/reference/), which describe how those apps behave in plain words.
- [AGENTS.md](AGENTS.md) holds the project's working rules. They are written for coding agents and apply to people too.

## Documents

- [TODO.md](TODO.md): the whole design as small tasks, each with the proof that it works.
- [docs/DESIGN.md](docs/DESIGN.md): the architecture, how each feature behaves on each system, the plan, and what is still unverified.
- [docs/reference/](docs/reference/): how [Tinycast](docs/reference/tinycast.md), [Vorssaint](docs/reference/vorssaint.md) and [Raycast](docs/reference/raycast.md) behave: where their windows sit, their keys and defaults, and how they work underneath.

## Credits

Bip owes most of its ideas to three apps I use every day: [Tinycast](https://github.com/abue-ammar/tinycast) for the launcher, [Vorssaint](https://github.com/vorssaint/vorssaint-utils) for keep awake, cleaning mode and the mixer, and FinderTab, a small app switcher of my own. Its behavior also follows [Raycast](https://www.raycast.com) in places, and its code layout follows [Nex](https://github.com/huacnlee/nex).

## License

[MIT](LICENSE).
