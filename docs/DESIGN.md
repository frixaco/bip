# Bip design and architecture

Bip is a Rust kernel that owns every OS integration and stays up, with a front end that can reload at any moment. On macOS and Windows the two are one process, and the front end is TSX on [NSH](https://nsh.dev). Extensions are full NSH apps that load straight from `~/.config/bip`, each surface in its own engine, so you can write a widget, save the file, and see it change without restarting anything. On Linux the same kernel runs as a daemon and [Quickshell](https://quickshell.org) draws the UI in QML, because NSH cannot make a launcher window there. macOS is the first target, Windows the second and Linux the third, starting with Hyprland and Omarchy. The [decisions at the end of this document](#decisions-you-made) are settled.

Bip replaces three apps you run today: Tinycast (launcher, hotkeys, clipboard, calculator), Vorssaint (keep awake, cleaning mode, volume mixer) and your own FinderTab. This document describes Bip's architecture and current macOS implementation (`~/.config/bip`, customizable `[hotkeys]`, and opt-in file search folders in Settings).

Three apps are the reference for how bip's features behave: [Tinycast](reference/tinycast.md), [Vorssaint](reference/vorssaint.md) and [Raycast](reference/raycast.md). Each file records where its windows sit, its keys and defaults, and how it works underneath. This document says what bip does, and it wins where the two differ.

## What bip does, and what it replaces

| Feature | Replaces | macOS | Windows | Linux | Milestone |
| --- | --- | --- | --- | --- | --- |
| Launcher: apps and script commands | Tinycast | yes | yes | yes | M1 |
| Actions for the selected row on ⌘K | Tinycast | yes | yes | yes | M1 |
| Global hotkeys for apps, scripts and commands (your ⌥1, ⌥2) | Tinycast | yes | yes | partly | M1 |
| Clipboard history with its own hotkey | Tinycast | yes | yes | partly | M1 |
| Plain-text configuration in your dotfiles | Tinycast `settings.json` | yes | yes | yes | M1 |
| File search | Tinycast | yes | yes | yes | M2 |
| Calculator, currency and unit conversion | Tinycast | yes | yes | yes | M2 |
| Launcher: system settings, system actions, quicklinks, site shortcuts, emoji | Tinycast | yes | yes | yes | M2 |
| Extensions and widgets with hot reload | Tinycast widgets, Raycast extensions | yes | yes | yes, written in QML | M3 |
| Dynamic island | new | notch | no | top pill | M3, the rest in M4 |
| Keep awake, including lid closed | Vorssaint | full | most | most | M4 |
| Cleaning mode | Vorssaint | yes | yes | partly | M4 |
| Volume mixer per app | Vorssaint | yes, boost | yes, no boost | yes, boost | M4 |
| App switcher: window pictures, no apps without windows | FinderTab | yes | no | no | M4 |

Linux means a Wayland compositor with layer-shell: KDE, Hyprland, Sway, niri or COSMIC. GNOME has no layer-shell, so bip does not run there. Hyprland comes first, with [Omarchy](#hyprland-comes-first-with-omarchy-as-the-reference-install) as the reference install. "Partly" on Linux means the feature depends on the compositor; the section for each feature says how. Milestones M1 to M4 are built on macOS. Windows follows as M5 and Linux as M6, and the Windows and Linux columns say what each feature can do once it is ported.

## The decisions that shape everything else

| Question | Decision | Reason |
| --- | --- | --- |
| How many processes? | One on macOS and Windows, plus a small guard process while closed-lid mode is on. Two on Linux: the bip daemon and Quickshell | A launcher is already a background app. Hot reload needs the front end to restart, never the kernel. |
| Which UI framework? | NSH on macOS and Windows, Quickshell on Linux | NSH gives TSX and the platform's own views, but cannot make a launcher window on Linux. Quickshell gives layer-shell windows and reload on save there. |
| Where does logic live? | Rust kernel with no NSH dependency | NSH's compatibility contract is not yet in force, and on Linux the same kernel runs with no NSH at all. |
| How do extensions run? | Each surface in its own NSH engine, loaded from unsigned TSX on disk | NSH's own extension packages need signatures, load only at app start, cannot unload, and share one VM. |
| How do extensions get "full access"? | Through bip's host API, which runs in Rust | NSH's sandbox rejects a wildcard for spawning processes. Rust code is outside that sandbox. |
| Which file search engine? | `fff-search`, behind a trait, with four additions | It is Rust, MIT, cross-platform, typo-tolerant and learns from use. Tinycast's is Swift, macOS-only and AGPL. |
| What needs an index? | Only files | Apps, settings, actions and commands are a few thousand items in memory, searched in under a millisecond. |
| Configuration format? | TOML files in `~/.config/bip`, the only source of truth | The settings window edits the same files and keeps your comments. |
| Code from Tinycast and Vorssaint? | Port behavior, write new code | Both are Swift and copyleft. Bip is Rust. See [decision 1](#decisions-you-made). |

## NSH draws macOS and Windows; Quickshell draws Linux

NSH gives bip most of the shell on macOS for free. Its `popup` window kind is a non-activating `NSPanel`: the source comment says "like Spotlight it takes the keyboard without bringing the app front", which is exactly what paste-into-previous-app needs. It also has global shortcuts, a tray, five window levels including one above the menu bar, Liquid Glass, a `bip://` URL scheme, `displays()` that reports the notch rectangle, and patched updates (signed OTA `.nshpkg` packages plus zstd delta archives).

| Need | macOS | Windows | Linux under NSH (GTK 4) |
| --- | --- | --- | --- |
| Palette that leaves the previous app active | yes | no: a focusable popup takes the foreground, so bip records and restores the previous window | no API for focus behavior |
| Position, always on top, all workspaces | yes | topmost only | none: "the window manager places and stacks windows itself" |
| Global hotkey | Carbon, no permission | `RegisterHotKey` | desktop portal only; the desktop may rebind or prompt |
| Window material | vibrancy, Liquid Glass | Mica, Acrylic on Windows 11 22H2+ | opaque |
| Tray | yes | yes | StatusNotifierItem; GNOME needs an extension |
| Notch geometry | `displays().cutouts` | none | none |

The Linux column is why NSH does not draw bip there. Quickshell does: it is a separate program that runs a folder of QML as layer-shell surfaces and reloads it on save, which covers the palette, the island and the cleaning overlay with no window code of our own. [The Linux section](#on-linux-the-kernel-is-a-daemon-and-quickshell-draws-the-ui) describes how it connects to the kernel. The kernel and every feature service are written against platform traits from the first day so that Linux is additive work. Apart from the throwaway sixth spike, no Linux code is written before macOS and Windows ship.

Two other routes to Linux were considered and dropped. Rune, the opencode team's Rust UI framework, has launcher windows on all three systems, but its UI is Rust view functions with a fixed set of scripted nodes, and its README says "Rune is pre-release". Patching NSH's GTK backend with `gtk4-layer-shell` would keep TSX on Linux, at the cost of carrying a fork of a framework that rewrote its window model a month ago.

NSH is young, and the design treats that as the main external risk. Its internal compatibility record says "No release is recorded yet", and its window model was rewritten on 2026-11-17. Bip pins both desktop SDKs and the Rust bridge to [v0.12.0](https://github.com/longbridge/nsh/releases/tag/v0.12.0), never to `main` or a nightly. It keeps all NSH types inside one bridge crate, and copies Nex's layout so that upstream fixes in Nex show the way.

## On macOS and Windows, one process: a kernel that stays up and TSX that reloads

```
┌───────────────────────────────── bip process ─────────────────────────────────┐
│                                                                                │
│  TSX on NSH: reloads at any time                                               │
│  ┌───────────── shell engine ──────────────┐    ┌── one engine per surface ──┐ │
│  │ palette · island · switcher · settings  │    │ extension: ai-usage        │ │
│  │ src/ui design system                    │    │ extension: amp-threads     │ │
│  │   <ExtensionSurface/> ──────────────────────▶ │ extension: yours           │ │
│  └──────────────────┬──────────────────────┘    └─────────────┬──────────────┘ │
│        module calls, signals, callbacks              nsh/host channel          │
│  ┌──────────────────▼─────────────────────────────────────────▼──────────────┐ │
│  │ ext/bip-native    bridge to TSX; extension host (watcher, bundler, views) │ │
│  ├───────────────────────────────────────────────────────────────────────────┤ │
│  │ crates/bip-core   kernel, no NSH dependency                               │ │
│  │   config · search and ranker · providers · hotkeys · clipboard · power    │ │
│  │   audio · input guard · windows · stores (SQLite) · IPC server            │ │
│  ├───────────────────────────────────────────────────────────────────────────┤ │
│  │ crates/bip-platform   one trait per capability: macos / windows / linux   │ │
│  └───────────────────────────────────────────────────────────────────────────┘ │
└────────▲────────────────────────────────────▲──────────────────────────────────┘
         │ local socket, JSON lines           │ only while closed-lid mode is on
    bip CLI · your scripts · agents      lid guard (restores sleep if bip dies)
```

The kernel holds everything that must not blink: registered hotkeys, the clipboard watcher, keep-awake assertions, audio taps, the file index and the stores. It runs on its own threads and never blocks NSH's engine thread, because NSH runs all windows of an app on one engine thread and "heavy JS work still blocks every window". Search, indexing and IO happen in Rust and reach TSX as results.

The bridge uses the three shapes Nex uses, and nothing else:

- A TSX call into Rust is a `#[module]` function. Synchronous functions return in the same call, which the palette uses for catalog search on every keystroke.
- State that TSX renders is a Rust `Signal`, which arrives in TSX as a reactive accessor: search results, clipboard entries, keep-awake state, mixer levels.
- Events are a `Callback` that Rust posts to, returning a `Stop` handle: hotkey pressed, config reloaded, extension rebuilt.

The repository follows Nex's layout, with the kernel split out so it can be tested without a window:

```
bip/
  App.tsx              shell root: palette, island, switcher and settings windows
  nsh.json  theme.json
  src/ui/              design system: tokens, materials, controls (the only styled code)
  src/state/           signals mirrored from the kernel; the commands table
  src/palette/  src/island/  src/switcher/  src/settings/
  src/features/        one folder per feature view: clipboard, mixer, keep-awake, cleaning
  ext/bip-native/      the one NSH module crate: bridge and extension host
  crates/bip-core/     kernel
  crates/bip-platform/ OS backends behind traits
  crates/bip-calc/     calculator engine, no clock and no network
  crates/bip-cli/      the `bip` command, the closed-lid guard and, on Linux, the daemon
  linux/quickshell/    QML front end for Linux: shell.qml, the Bip socket client, one folder per surface
  packages/api/        @bip/api: TypeScript types and runtime for extensions
  extensions/          first-party extensions, written against the public API only
  tests/               nsh test suites; kernel tests live beside the crates
  scripts/             package.sh: nsh package, then the copy and re-sign step
```

Sharing one process has a price on macOS and Windows: a native crash in NSH takes the kernel down with it, and with it the hotkeys and clipboard capture. Bip accepts that for the synchronous search call and for one set of permission grants, and [recovers from a crash](#after-a-crash-launchd-starts-bip-again) as described at the end of this section. If NSH itself has to go, the kernel and its API stay, and a new front end connects over the socket the way Quickshell does.

Bip runs as an accessory app with no Dock icon and no place in ⌘Tab. NSH supports this directly: `macos.activationPolicy` in `nsh.json` becomes `LSUIElement` in the packaged app.

A program started at login does not get your shell's environment, so `claude`, `codex` and `amp` would not be found on its `PATH`. At launch the kernel runs your login shell once, with `-ilc`, and uses that environment for script commands and for every `exec` an extension makes. Tinycast starts a new shell for each command instead. An `[env]` table in the configuration overrides it.

While closed-lid mode is on, the `bip` command runs as a small guard that waits for the app to exit, turns system sleep back on and puts the Mac to sleep if the lid is shut, so a crash cannot leave the Mac awake in a bag. The file indexer may also move into a child process if the spike shows it bloats the main process, which is the reason Tinycast gives for its own helper. No bip process runs as root.

The `bip` command talks to the running app over a local socket: a Unix socket on macOS and Linux, a named pipe on Windows. It carries JSON lines. This is how scripts and agents reach bip: `bip run <command>`, `bip island push`, `bip keep-awake 1h`, `bip config check`, `bip ext reload`. The command sits inside the app, at `Contents/Helpers/bip`. Programs that bip starts find it there, and for your own shell you add that folder to your `PATH` once. The same socket makes bip single-instance on macOS, where NSH does not report a second launch.

The socket is open to your user only: a file with mode 0600 in a per-user directory, and a named pipe restricted to your account on Windows. Any program running as you can therefore drive bip, read clipboard history and run commands through it. On macOS that is more than such a program can do alone: bip may hold Accessibility and Full Disk Access, and macOS counts a program that bip starts as bip. [The permissions section](#permissions-are-requested-when-a-feature-is-first-used) says how bip withholds those permissions from what it starts. Bip's own data and actions stay open, so another program can read your clipboard history or trigger a paste, and bip cannot tell it from the `bip` command. Each connection opens with the protocol version, and the `bip` command and the QML refuse a kernel that speaks another one.

On Linux this socket also carries the whole UI. The kernel therefore has one API of calls, state subscriptions and events, and the NSH bridge and the socket are two transports for it: a module function or a request, a `Signal` or a subscription, a `Callback` or an event line. The API is designed in M1, although Linux is M6, so that a search on every keystroke works over the socket from the start.

### After a crash, launchd starts bip again

NSH's own launch at login registers `SMAppService.mainApp`, which opens an app at login and does nothing after a crash. On macOS bip ships its own launchd agent inside the app instead and registers it through `SMAppService`. Five rules make the restart work:

- The agent sets `KeepAlive` to `SuccessfulExit = false`, so launchd starts bip at login and again after any exit by a signal or with a failing status. A normal quit returns 0 and stays quit.
- Only a quit, restart or update that was asked for may return 0, and bip never stays up with a dead UI. On earlier 0.10 releases, a panic on the shell's engine thread ended that thread and left the app running with windows that no longer answer, whereas newer NSH builds end the app with status 0, which launchd would read as a normal quit. Neither brings bip back. The kernel therefore installs a panic hook, and the shell tells it which thread its engine runs on. A panic on that thread makes the kernel exit with a failing status, and so does any exit that was not asked for. A panic in an extension's engine does not: that surface stops and bip stays up. A shell that hangs without a panic is not detected.
- Opening bip by hand asks launchd to start the agent and then exits, because launchd restarts only the copy it started. If you have switched the agent off under Login Items in System Settings, bip runs as an ordinary app with no restart after a crash, and the settings window says so.
- Bip writes a start marker at launch and clears it after 20 seconds or at a normal quit. When two starts in a row leave the marker behind, the next one runs with extensions off and a toast says so. **Manage Extensions** turns them back on one at a time. Without this rule, a widget that crashes NSH would crash it again at every restart.
- Restarting has an end. Each start that finds the last run died is counted, and the fifth within ten minutes shows a notification, if you have allowed them, and exits with status 0, so launchd leaves bip down until you open it. That start runs with extensions off and shows the last error.

A crash can also leave system settings changed: disabled sleep, the built-in display's brightness and muted speakers. The [keep-awake](#keep-awake-matches-vorssaint-and-closed-lid-mode-costs-one-admin-prompt) and [headphones](#when-headphones-disconnect-bip-pauses-what-is-playing) sections say how each is put back. How Windows starts bip again after a crash is decided in M5.

## On Linux the kernel is a daemon and Quickshell draws the UI

On Linux `bip daemon` runs the kernel with no window: `bip-core`, the Linux backends in `bip-platform` and the socket server, with no NSH and no GTK. Quickshell runs bip's QML and connects to that socket with its `Socket` type. The QML holds no logic and no state of its own. It sends calls, subscribes to state and draws what arrives, which is the role TSX has on macOS, with the socket in place of the NSH bridge.

```
┌───── quickshell: qs -p <bip's QML> ─────┐          ┌────────── bip daemon ──────────┐
│ palette · island · cleaning overlay     │   JSON   │ bip-core       kernel          │
│ mixer · clipboard · settings            │◀────────▶│ bip-platform   linux backends  │
│ Bip.qml   the one socket client         │   lines  │ socket server                  │
│ your extensions' QML                    │          └────────────────▲───────────────┘
└─────────────────────────────────────────┘                           │
                                                 bip CLI · compositor key bindings · scripts
```

Quickshell supplies what only a Wayland client with its own surfaces can do. The types below are from its 0.3.2 documentation.

| Need | Quickshell type | Limit |
| --- | --- | --- |
| Palette, island and overlay windows | `PanelWindow` with `WlrLayershell` (`layer`, `keyboardFocus`, `namespace`) | needs layer-shell, which GNOME lacks |
| Blur behind the palette | `BackgroundEffect` | which compositors honor it is not verified |
| Cleaning mode | an overlay surface with exclusive keyboard focus, plus `ShortcutInhibitor` | the compositor may keep some of its own shortcuts |
| The link to the daemon | `Socket` with `SplitParser`, one JSON message per line | none known |
| Global hotkeys | `GlobalShortcut`, which exists for Hyprland only | Hyprland's own config still binds the key to it; elsewhere the portal or a compositor key binding, as the hotkeys section says |

The daemon keeps everything else, including things Quickshell could do itself: the app list (`DesktopEntries`), per-app volume (its Pipewire service) and idle inhibition (`IdleInhibitor`). One owner per fact keeps configuration, the `bip` command and behavior the same on every OS.

The daemon starts Quickshell as a child with `qs -p` pointed at bip's QML folder, and starts it again if it exits. Bip on Linux is therefore two installs, the `bip` binary and your distro's `quickshell` package, but one thing to launch. The compositor launches it, at session start, because the daemon needs the session's Wayland socket for clipboard capture. A system service would not have it.

The choice has four costs:

- Widgets are written twice. An extension that should run on Linux adds QML beside its TSX, and its manifest names the file with a `qml` key next to `entry`. The two share no code. On Linux the whole extension is QML, because the daemon has no JavaScript engine. That includes its `[[background]]` task, which names a QML file with the same `qml` key. Bip's Quickshell process loads that file once as an object with no window, so the task still runs once however many surfaces show the widget, as [on macOS](#extensions-are-full-nsh-apps-one-engine-per-surface). For background tasks, writing it twice may be avoidable: NSH's engine crate lists no platform crate among its dependencies, so the daemon might run an extension's background entry headless and leave only the views to write twice. I have not tried it.
- The `[access]` table is not enforced on Linux. Extension QML runs inside Quickshell with your full rights and can start any program through Quickshell's `Process`. That matches the trust model while every extension is yours.
- The socket is a UI protocol, not just a command channel, which is why it is designed in M1.
- Quickshell is pre-1.0. Its install guide says "There will be breaking changes before 1.0, however a migration guide will be provided". Bip names the Quickshell version it was tested with and keeps its QML thin.

The kernel stays in the daemon, and the socket stays the only link to it. Quickshell can load native QML modules, as the Caelestia shell does with a C++ plugin, so the kernel could run inside Quickshell. It does not, because a crash or restart of the UI would then end keep-awake sessions, the lid lock and clipboard capture, and the `bip` command needs the socket in any case.

One native piece is held as an option: a QML plugin written in Rust with cxx-qt that holds no kernel code. It would speak the socket protocol and give QML typed list models, so QML does not parse JSON on each keystroke. It is built only if spike 6 shows that JSON lines miss the 8 ms keystroke target in [the search section](#search-one-ranker-and-only-files-need-an-index). It has two costs. cxx-qt builds dynamic QML plugins "with CMake only", so Linux gains a CMake build beside Cargo. And a plugin is compiled against each distro's Qt, so Linux becomes a package per distro and stops being one binary.

Quickshell is LGPL-3.0. Bip runs it unmodified as a separate program, which the LGPL permits for a program under any license. Quickshell also draws panel windows on X11, and the X11 rows in the feature tables say what the daemon can do there, but an X11 session is not a target and nothing about it is tested.

### Hyprland comes first, with Omarchy as the reference install

Omarchy 4.6.1 is Arch with Hyprland, and its whole desktop is one Quickshell instance, `omarchy-shell`, that loads the bar, menu, dock, clipboard manager and notifications as plugins. Its base package list already has `hyprland`, `quickshell`, `wl-clipboard` and `xdg-desktop-portal-hyprland`, so on Omarchy bip is one install, the `bip` binary. Hyprland's config is Lua there, as it is in every Hyprland from 0.55.

Bip runs its own Quickshell process beside `omarchy-shell` and is not an Omarchy plugin. One QML front end then serves every compositor, and a mistake in bip's QML cannot take the bar down with it, because Omarchy plugins run unsandboxed inside the desktop's own process. The cost is a second Quickshell process, whose memory is not measured, and bip does not sit in Omarchy's bar. A small Omarchy bar-widget plugin that shows island state can be added later without changing this.

Hotkeys work the way Omarchy's own do. Its shell registers `GlobalShortcut`s under the app id `omarchy`, and its Lua binds keys to them with `hl.dsp.global("omarchy:<name>")`, so a keypress starts no process. Bip does the same under the app id `bip`. `[hotkeys]` in `config.toml` stays the only place a key is written: the daemon writes `~/.local/state/bip/hyprland.lua` from it, and your `~/.config/hypr/hyprland.lua` loads that file with one line.

```lua
-- ~/.local/state/bip/hyprland.lua, written by bip from [hotkeys]. Do not edit.
hl.unbind("SUPER + SPACE")
hl.bind("SUPER + SPACE", hl.dsp.global("bip:hotkey.super-space"), { description = "Bip" })
hl.bind("ALT + code:10", hl.dsp.global("bip:hotkey.alt-1"), { description = "Rex" })
hl.layer_rule({ match = { namespace = "^bip-" }, blur = true, ignore_alpha = 0.3 })
hl.on("hyprland.start", function() hl.exec_cmd("bip daemon") end)
```

`bip hyprland install` writes this file the first time and prints the line to add at the end of `hyprland.lua`, after Omarchy's own bindings so the unbind takes effect: `local f = loadfile(os.getenv("HOME") .. "/.local/state/bip/hyprland.lua"); if f then f() end`. On a new machine your dotfiles may arrive before bip has written its file. The line then does nothing, where a plain `dofile` would raise an error, and running `bip hyprland install` once writes the file. The file also starts the daemon with the session and blurs what is behind bip's surfaces through a layer rule, which is how Omarchy's glassy look blurs its own.

Each shortcut is named after its key, not its action, so changing what `alt+1` runs is a change in the daemon only and Hyprland's config stays as it was.

The `hl.unbind` is what lets a bip key replace an Omarchy default, which is how Omarchy's own `o.rebind` works. Bip takes a key from Omarchy only when `[hotkeys]` names it.

| On Omarchy | What Omarchy does | What bip does |
| --- | --- | --- |
| `SUPER + SPACE` | opens the Omarchy menu | takes it only if `[hotkeys]` binds it; the Omarchy menu then needs another key |
| `SUPER + 1` to `0` | switch workspaces; `ALT + 1` to `0` are unbound in its defaults | binds what `[hotkeys]` says, so the ⌥1 and ⌥2 table carries over as `alt+1` and `alt+2` |
| Clipboard | `omarchy.clipboard` on `SUPER + CTRL + V`, fed by `wl-paste` | keeps its own history in the daemon, so both can run, each on its own key. Bip pastes through Hyprland's key dispatcher, as Omarchy's universal paste does, with Ctrl+Shift+V in terminals |
| Settings and actions | the Omarchy menu, defined in `omarchy-menu.jsonc` with about 400 actions, plus your overlay file | reads both files into the catalog, so each entry is a palette row that runs its `action` |
| Idle | its idle service starts the screensaver after 150 s and locks after 300 s, and stands down while an app holds an `org.freedesktop.ScreenSaver` inhibit | keep awake takes that inhibit beside its logind lock |
| Lid | Hyprland's lid switch runs a script that locks the session unless an external display is in use; logind decides whether to suspend | closed-lid mode holds a logind lid lock; the session still locks |
| Theme | the active theme is in `~/.local/state/omarchy/current/theme`, with colors in `colors.toml` | `theme = "omarchy"` makes the daemon read those colors into bip's tokens and follow a theme switch |
| AI limits | an Agents panel fed by 23 collector scripts that write one JSON record per provider to `~/.local/state/omarchy/agents/usage/` | on Omarchy the AI Usage extension reads those records and does not collect again; Amp has no collector there, so bip's own Amp feed stays |

Everything in this section comes from reading Omarchy at tag `v4.6.1` and Hyprland's wiki. None of it was run.

## Extensions are full NSH apps, one engine per surface

An extension is a folder of TSX in `~/.config/bip/extensions/<name>/`. It can draw anything NSH can draw, including `Canvas`, `Shader`, `WebView`, virtualized lists and native text input, because it is an NSH app and its views are real platform views. This is the "show any UI" requirement, and it is the main difference from Raycast and Tinycast, where an extension sends a tree of predefined components. This section describes macOS and Windows. On Linux the same folder holds QML, as [the Linux section](#on-linux-the-kernel-is-a-daemon-and-quickshell-draws-the-ui) explains.

NSH's built-in extension packages cannot do this job. They need a signed `.nshpkg`, they "run from the next start", "an extension cannot be unloaded", and each "runs in the same VM, with the same access" as the app. Bip uses NSH's embedding API instead. NSH's embedding guide says "each view is an independent engine, so a host can show several at once", and a desktop `AppView` loads plain JS source at run time with `view.load(Bundle::source(code))`. NSH's bundler is a Rust crate with no Node dependency, so bip compiles TSX itself.

```
save Widget.tsx
   │  event-driven notify watcher (Rust, ~100 ms debounce, zero polling at rest)
   ▼
nsh-bundler: strip types, compile JSX, bundle to one module     background thread
   │  error? show file:line in a toast, keep the old version running
   ▼
AppView::load(Bundle::source(js)) on each live surface of that extension
   │
   ▼
new code is on screen; state kept in bip.state() survives, component-local signals reset
```

A manifest declares what an extension contributes, so the palette can list its commands without running any of its code. Each surface runs in an engine of its own, and so does a background task. An engine starts when its surface becomes visible or its timer fires, and task/search engines stop after 30 s idle. Dynamic Island widget engines stay warm in an island `AppView` cache across notch expand/collapse so reopening the notch renders immediately with zero QuickJS boot, and are evicted when the extension is disabled, reloaded, or removed, or when the island is switched off. Island surfaces also receive a forced-dark blackout theme override so island tiles stay dark even when macOS is in Light Mode. A search provider's engine starts when the palette opens. A background task and a search provider have no surface, so each runs in an offscreen `AppView`. Task timeouts match their workload: 2 s for `search`, 15 s for `action` commands, and 30 s for `[[background]]` tasks.

```toml
# ~/.config/bip/extensions/ai-usage/extension.toml
name  = "ai-usage"
title = "AI Usage"
api   = "1"
default_enabled = true # honored only for signed bundled extensions

[[command]]            # a row in the launcher
id = "show"
title = "AI Usage"
mode = "view"          # view | action
entry = "src/View.tsx"

[[widget]]             # a unified tile; the user places it in launcher cards and/or island.modules
id = "limits"
title = "AI Limits"
entry = "src/Widget.tsx" # or separate launcher_entry / island_entry
surfaces = ["launcher", "island"]
launcher_span = 8      # 3 | 4 | 6 | 8 | 9 | 12 (default 6)
island_size = "half"   # "half" | "full" (default "half")

[[background]]         # runs with no UI (30 s call timeout)
entry = "src/poll.ts"
every = "3m"

[[setting]]            # rendered inline in Manage Extensions → Settings
key = "limit_warning"
title = "Low quota threshold (%)"
type = "choice"        # bool | string | choice | secret
options = ["10", "20", "30"]
default = "20"
description = "Show remaining quota in amber at or below this percentage."

[[setting]]
key = "claude_api_key"
title = "Claude API Key"
type = "secret"        # requires [access].secrets = true; stored in OS Keychain
placeholder = "sk-ant-…"

[access]
exec = ["codex", "agy"]        # or "*"
net = ["api.anthropic.com"]
secrets = true
# clipboard = true              # the clipboard and its history
# inherit_permissions = true    # programs it starts keep bip's macOS permissions
```

Extensions contribute six kinds of thing: commands, widgets (unified across launcher cards and Dynamic Island tiles), search providers, background tasks, settings (`[[setting]]`), and hotkey actions. A widget declares `title`, `surfaces` (`["launcher", "island"]`), `launcher_span` (`3 | 4 | 6 | 8 | 9 | 12`, default `6`), `island_size` (`"half" | "full"`, default `"half"`), and either a shared `entry` or optional per-surface `launcher_entry` / `island_entry`. Inside a widget, `bip.surface` reports `{ kind: "view" | "launcher" | "island", size: "compact" | "half" | "full" }` so a single component can adapt its layout to each surface. The shell places widgets with `<ExtensionSurface>`, a native component whose platform view is that extension's `AppView`.

An `AppView` owns one engine, so a widget placed in both the launcher and the island runs twice. `bip.state()` keeps the copies in step: the kernel holds serialized JSON values up to 64 KiB per key, and a write from one engine reaches the others as an event and survives hot reloads. Ordinary signals stay local to their surface. Work that should happen once, such as polling a provider, belongs in `[[background]]`, which runs once however many surfaces are visible.

Extensions reach the machine through `@bip/api`, which calls the kernel over NSH's host channel (`host.call`, `host.on`). The kernel checks each call against the extension's `[access]` table and then does the work in Rust, outside NSH's sandbox. That is how an extension gets a real `exec` when NSH's own `process` module accepts only exact command names.

`[access]` also has to limit what NSH offers by itself, because `fetch`, `WebSocket` and NSH's `Clipboard` never pass through the kernel. A bundle with no capability declaration gets the network, the clipboard and control of the app, but no host calls, so bip's own API would be refused. Bip therefore writes a declaration from the manifest and attaches it to the bundle before loading it:

| In `[access]` | In the NSH declaration |
| --- | --- |
| nothing; every extension gets this | `host`, so `@bip/api` can reach the kernel |
| `net` | `network.hosts` and `webview.hosts` |
| `clipboard` | nothing: the kernel serves it and checks the table, and NSH's own `Clipboard` stays off |
| `exec`, `fs` | nothing: the kernel does the work and checks the table |

Every other NSH capability stays off.

| API area | What it offers |
| --- | --- |
| `surface` | synchronous `{ kind: "view" \| "launcher" \| "island", size: "compact" \| "half" \| "full" }` metadata |
| `exec` | run declared programs (`[access].exec`) with stdin/timeout using the user's login-shell environment |
| `fs` | sandboxed `readText`, `writeText`, `remove`, `list` in the extension's private data directory |
| `fetch`, `WebSocket` | NSH's globals, limited to the hosts in `net` |
| `state`, `storage`, `secrets`, `settings` | reactive 64 KiB JSON state across reloads/surfaces; persistent 64 KiB JSON KV store; OS keychain (`[access].secrets`); reactive declared `[[setting]]` values (`get`, `list`, `onChange`, `values`) |
| `clipboard` | `readText`, `writeText`; needs `[access].clipboard = true` |
| `openUrl` | open an external `http(s)` URL in the default browser |
| `apps`, `windows` | `apps.list`, `apps.frontmost`, `apps.launch`; `windows.list`, `windows.focus` (requires Accessibility + `[window_access]`) |
| `launcher` | `pushView`, `toast`, `hud`, `close`, and launcher card `⌘K` actions (`setCardActions`, `onCardAction`) |
| `search` | register a provider that answers queries |
| `island` | `push` and `end` extension-owned activities, with optional `when` bundle filter and `sound` (`"done" \| "attention"`) audio cues |
| `hotkeys`, `power`, `audio` | `hotkeys.list`; `power.hold` / `release`; `audio.snapshot`, `setAppVolume`, `setAppMuted` |
| `ui`, `<Ring>` | bip's V5 class presets (including `ui.islandTile`, `ui.islandHeading`, `ui.islandTitle`, `ui.islandMuted`, `ui.islandRow`) and `<Ring>` circular gauge component |

An extension can import npm packages, which bip's bundler compiles in. The engine is QuickJS, not Node: NSH provides `buffer`, `crypto`, `fs/promises`, `net`, `os`, `path`, `process`, `url`, `websocket` and `zlib`, and a package that needs any other Node built-in does not load. Raycast extensions do not run in bip.

Currently, Bip accepts static ES imports of `@bip/api`, relative files and installed packages inside the user extension's folder. Resolution runs before the guest's permissions apply, so even `package.json` lookups use a directory handle limited to that folder. Bip compiles the reachable modules into one in-memory bundle with named chunks. It does not yet expose Node built-ins to these packages. User manifests declaring `[access]` (`exec`, `net`, `secrets`, `clipboard`, `inherit_permissions`) stay disabled until approved in **Manage Extensions**, and any change to `[access]` invalidates the grant until re-approved. Signed first-party extensions bundled inside the app (`Contents/Resources/Extensions`) are trusted by the app's code signature without a manual approval prompt; if a user overrides a bundled extension on disk in `~/.config/bip/extensions/<name>/`, Bip revokes automatic trust and requires explicit approval of its `[access]` table.

An extension that needs something the API lacks ships a helper executable and talks to it over `exec`. Extensions cannot load Rust at run time, because NSH compiles Rust modules into the app.

Trust is simple while every extension is yours. An extension in your config folder gets what its manifest asks for, including `exec = ["*"]`, and bip asks once when an `[access]` table first appears or changes. Each engine has NSH's embedding limits, which default to a 256 MB heap and 2 seconds per synchronous JS call, so slow JavaScript stalls one surface and nothing else. A marketplace with stricter defaults is out of scope.

A native crash is not contained. Every engine is a thread in bip's process, so a crash in NSH's native code that one extension triggers takes down all of bip, with its hotkeys and clipboard capture. Only a Rust panic inside an extension's engine stays inside that engine's thread, and then that surface alone stops. Tinycast runs each extension in a process of its own. Bip cannot do that with NSH, because an `AppView` is a view in the process that owns the window. [Crash recovery](#after-a-crash-launchd-starts-bip-again) brings bip back, without extensions if the crash repeats.

Managing extensions lives in the palette's **Manage Extensions** view. It persists enable/disable state and provenance in `StateDb` v3 (`ext_state` and `ext_settings` tables), shows each extension's running state, call count, heap ceiling, last error, and recent logs, and renders an inline **Settings** drawer directly from `[[setting]]` (`bool`, `string`, `choice`, and Keychain-backed `secret` fields). From the same view you can **Install** from the bundled catalog (`bundled:<name>`), a local folder, or an `https://` Git repository (with dry-run manifest and compile verification of every entry before staging into `~/.config/bip/extensions/`), **Verify** any extension, **Update** a Git/local install or reset a user override back to the bundled copy, **Approve/Revoke** `[access]`, **Reload**, or **Remove** user extensions. `bip ext new <name>` writes a folder with a `tsconfig.json` and the `@bip/api` types, so the editor completes the API.

Bip's own first-party extensions are written against `@bip/api` only and ship inside the app bundle:
- **`ai-usage`** (`default_enabled = true`): bundled and active by default on fresh installs, trusted by the app's signature unless overridden on disk. Provides the `ai-usage/limits` widget on both launcher cards and Dynamic Island, plus the **AI Usage** command view and `claude_api_key` / `limit_warning` settings.
- **`amp`**: bundled and one-click installable from **Manage Extensions** (inactive until installed). Provides the `amp/threads` widget on both launcher cards and Dynamic Island, the **Amp Threads** command view, and `api_token` / `sounds` settings.

One part of this design goes beyond what NSH documents, and the first spike tests it: mounting an `AppView` inside another NSH window as a native component. NSH documents both halves separately. If it fails, extension surfaces become child windows that bip positions over the shell.

True hot module replacement, where unchanged components keep their state, exists in NSH's dev server and takes about 120 ms from save to screen, but it is compiled in only with the platform crates' `dev` feature and NSH does not document using it in a packaged app. **Settled decision (`M3-06`):** Bip keeps whole-extension reload on save in packaged builds rather than shipping NSH's `dev` hot-patch feature, for smaller binary size and cleaner isolation. State kept in `bip.state()` survives reload while component-local signals reset; the shell itself still gets full hot reload during development from `nsh run`.

## Configuration is one folder of plain text

```
~/.config/bip/                  %APPDATA%\bip on Windows; BIP_CONFIG_DIR overrides
  config.toml                   every setting you changed, and nothing else
  config.d/*.toml               optional fragments, merged in name order
  os/<macos|windows|linux>.toml per-OS overrides, merged after the fragments
  hosts/<hostname>.toml         per-machine overrides, merged last
  commands/                     script commands: any executable with a header
  extensions/<name>/            your extensions
  theme.toml                    design token overrides
```

The files are the only source of truth. The settings window writes the same files with a format-preserving editor (`toml_edit`), so your comments and ordering survive a change made in the UI. Defaults are never written, which keeps the files a short list of what you chose.

The settings window changes a value in the file that supplies it. If `hosts/<hostname>.toml` overrides `config.toml`, the change goes to the host file, because a change to `config.toml` would have no effect. The window shows that file's name beside the setting. A value that no file sets yet goes to `config.toml`. When the file is a symlink, as stow makes it, bip rewrites the file it points to and leaves the link in place.

```toml
[hotkeys]                              # every global binding lives in this one table
"cmd+space"   = "bip.toggle"
"cmd+shift+c" = "clipboard.history"
"alt+1"       = "app:com.superlogical.rex"
"alt+2"       = "cmd:helium-mcp"

[launcher]
reopen_within = "30s"                  # "0s" always starts clean
widgets = [                            # one list per row, two rows at most; widths in twelfths
  ["ai-usage/limits:8", "keep-awake:4"],
]

[clipboard]
keep = "forever"                       # 1d, 3d, 1w, 2w, 1mo, 3mo, 1y or forever
max_item = "1GB"                       # copied files are references and never count
ignore_apps = [
  "com.apple.Passwords",
  "com.apple.keychainaccess",
  "com.1password.1password",
  "com.1password.safari",
  "com.agilebits.onepassword7",
]

[files]
roots = []                             # opt-in on first launch; pick folders or click "Add Home (~)" in Settings
hidden = false
enter = "reveal"                       # reveal or open; ⌘Enter does the other one

[calculator]
currency = "UZS"                       # for an amount with no target, such as 100 usd

[web_search]
with = "google"                        # google, claude, chatgpt or an address with {query}

[actions]
confirm = ["restart", "shut-down", "log-out", "empty-trash", "quit-all"]

[keep_awake]
display_may_sleep = true
lid_closed = true
display_off_when_lid_closed = true
stop_at_battery = 20
stop_when_hot = true                   # ends a closed-lid session when the Mac runs hot
start_on_power = true
start_on_external_display = true
start_with_apps = []                   # bundle IDs, any one counts as the app condition
match = "any"                          # any or all enabled conditions
unplug_delay = "0s"                    # only the power condition gets this grace period
pause_while_locked = false
start_at_launch = false
move_pointer = false
pointer_interval = "5m"               # 1m, 2m, 5m, 10m or 15m

[switcher]
enabled = false                        # opt in after quitting FinderTab
window_pictures = true
hide_apps_without_windows = "all"      # all, finder or none

[window_access]                       # extension folder name → boolean, default false
# example = true                      # allow reading window titles and focusing windows

[island]
open_on = "hover"                      # hover or click
haptics = true
full_screen = "hide"                   # hide or show
finished_for = "5s"
modules = ["ai-usage/limits", "servers", "shelf"] # built-ins ("servers", "shelf") and "<ext>/<widget>" tiles
show_awake = true
show_servers = true
show_shelf = true
show_media_hud = true
processes = ["opencode"]               # programs to list that open no port

[updates]
mode = "ask"                           # install, ask or off
feed_url = "https://github.com/frixaco/bip/releases/latest/download/latest.json"
# check_interval_hours = 24            # optional 1 to 168 hours; omit for five minutes
```

The example spells out many settings to show their names, and apart from your hotkeys and `processes` the values are the defaults. A real file holds only what you changed.

One dotfiles repo serves all three systems through the `os/` files. What differs per OS goes there: an app is `app:com.superlogical.rex` on macOS and a desktop entry id on Linux, and ⌘Space on a Mac is `super+space` elsewhere. A key is named by its position on a US keyboard, so a hotkey stays on the same physical key when you switch input language.

A script command is an executable in `commands/` with a comment header. Your current Tinycast command becomes this file:

```sh
#!/bin/sh
# bip.title = Helium (MCP)
# bip.icon  = globe
# bip.mode  = silent          # silent | hud | output
# bip.cwd   = ~               # optional working folder; defaults to home folder
open -a Helium --args --remote-debugging-port=9222
```

Up to three `# bip.argument = Label` lines ask for nonempty positional arguments, in order. Bip passes each answer as one argument, without shell interpolation. `# bip.cwd = <path>` sets the command's starting folder (expanding `~`, defaulting to your home folder when omitted). `# bip.timeout = 30s` is the default, in whole seconds from 1 to 3600. `silent` shows no output, `hud` shows the final line for two seconds without taking focus, and `output` streams stdout into a dismissible view. Dismissing the view lets the command finish in the background. Windows starts silent commands without waiting or tracking their children. Only launch errors are reported for these commands. For monitored commands, the timeout applies and a failure shows the exit status and stderr.

You never have to create scripts or touch `config.toml` by hand: **Settings → Hotkeys** provides **+ Command** (a dedicated Command Editor with name & icon picker, multiline command, inline shortcut recorder, optional alias, `Run In` folder picker, output mode, up to three arguments, and `Show in root search`) and **+ Shortcut** (a searchable picker across installed apps, custom commands, built-in tools, and extensions). Both write the underlying executable script (`0755`) in `commands/` and `[hotkeys]`/`[aliases]`/`[hidden]` entries via the unified `commands.*` kernel API (`commands.list`, `commands.save`, `commands.delete`, `commands.targets`), rescanning the catalog immediately.

On macOS a script runs without bip's own permissions, such as Full Disk Access. A script that needs them adds the header `# bip.inherit_permissions = true`. Bip asks once before the first such run and again when the file changes.

Bip reloads configuration when a file changes. It parses the whole set, validates it against the schema, and applies only the sections that differ. An invalid file changes nothing: the last good configuration stays active and a toast names the file and line. The watcher follows symlinks and watches the parent directory, so stow, chezmoi and editors that save by renaming all work.

Machine state never enters this folder. Clipboard history, usage ranking, the file index, extension storage and logs live in the OS data directory (`~/Library/Application Support/com.frixaco.bip`, `%LOCALAPPDATA%\bip`, `$XDG_STATE_HOME/bip`), and secrets live in the OS keychain. Each store carries a schema version and migrates forward at launch. Setting up a new machine is cloning your dotfiles and launching bip. `bip config check` validates the files from a terminal or CI, and `bip config schema` prints a JSON Schema for editor completion.

Bip reads `~/.config/bip` and leaves the launcher shortcut customizable in `[hotkeys]` (for example, `"cmd+space" = "bip.toggle"`). `[aliases]` maps row ids to strings, `[hidden]` and `[favorites]` map them to booleans, and `[quicklinks]` maps site shortcuts to URL templates. These tables default to empty overrides. `clipboard.enabled` and `island.enabled` are booleans, both off until you opt in, so starting Bip alongside your existing utilities starts neither a clipboard recorder nor a second notch panel. `files.roots` starts empty (`[]`) on first launch until you pick folders or enable `~` with the one-click **Add Home (`~`)** option in Settings, so macOS TCC prompts for Desktop, Documents, and Downloads never ambush you unexpectedly at launch. The default widget row pairs AI limits (remaining rings) with an interactive Keep Awake card. A provider without access shows its connection state, never a made-up value.

`launcher.favorite_order` is an array of row ids. It defaults to empty, which leaves favorites in file order. Moving a favorite writes the order without moving settings between files. An empty URL disables a built-in quicklink.

The login agent is opt-in through the signed package's General settings. Its registration belongs to macOS, not to synced dotfiles. The host-specific filename uses the local name returned by `hostname` without a network lookup.

`island.modules` is a single ordered list that holds both built-in modules (`"servers"`, `"shelf"`) and extension widgets (`"ai-usage/limits"`, `"amp/threads"`, `"<ext>/<widget>"`), defaulting to `["ai-usage/limits", "servers", "shelf"]`. `island.show_awake`, `island.show_servers`, `island.show_shelf`, and `island.show_media_hud` toggle built-in island strips without losing your module order. `island.media_keys` is a boolean, off by default. When enabled, Bip handles volume and brightness only with full Accessibility access, no conflicting key filter and a visible island. If access is missing, **Open Settings** in Dynamic Island settings takes you to the permission pane. Bip checks again when that window regains focus and at each press. A missing heartbeat returns the keys to macOS within 2.5 seconds. Extension-specific options (such as AI Usage's `claude_api_key` and `limit_warning`, or Amp's `api_token` and `sounds`) live in each extension's `[[setting]]` schema and are edited inline in **Manage Extensions**.

## The palette is a full window, and ⌘K lists what you can do with a row

Settings opens in its own normal window. Changing focus or opening the other window leaves both windows open. `bip.toggle` and repeated view shortcuts show or refocus the palette. Extensions cannot dismiss it with `launcher.close`.

The palette opens at its fixed full size (`748×476`) centered horizontally with its top edge 18% of the way down the usable part of the display, and it does not move or resize while you type. Across all 5 lenses (`All`, `Clipboard`, `Mixer`, `Files`, `Servers`, switched with `Tab`/`⇧Tab` or click), the `54 pt` top search/header bar stays locked at the top with a muted monochrome `16 pt` leading icon at the exact same coordinates, and the `38 pt` **lens strip** sits directly underneath it with zero vertical or horizontal shift (Clipboard uses stale-while-revalidate status and entry caching so switching `All` ↔ `Clipboard` never flickers). Below the lens strip sits the central content area (widgets, generic Pinned items, and Recent items on `All`, or the active lens view). There is no bulky bottom footer bar; a single subtle **`?`** button at bottom-right opens the keyboard shortcuts reference so central content expands vertically.

| Moment | What happens |
| --- | --- |
| Esc | clears the text, then goes back one view, then closes the palette |
| You open, copy, paste or run a result | the palette hides before the action starts; reopening starts at All with an empty search, even while the action runs |
| An action fails or needs input, confirmation or script output | the palette returns for the error, prompt or output unless you already started another search |
| You navigate, edit, preview or choose Paste and Keep Open | the palette stays open |
| You close it halfway and reopen it within 30 seconds | the same view, text and selected row come back |
| You reopen it later | a clean start |
| Nothing matches | the list says so and offers nothing else |

Web search is therefore something you ask for. A site shortcut is a short word followed by your search, such as `yt lofi`. Bip comes with `g` for Google, `yt` for YouTube, `gh` for GitHub and `tr` for Google Translate. Each is a quicklink whose alias is that word, so you change, remove and add them as quicklinks.

The **Search the Web** command takes any text and opens Google in your browser. `with` under `[web_search]` changes that. You can pick Claude or ChatGPT independently of the AI limits card. The command opens a new chat with your text filled in. Claude documents its link, `claude://claude.ai/new?q=`, which fills in the prompt and does not send it. The ChatGPT link, `https://chatgpt.com/?q=`, is not documented and may stop working.

### ⌘K shows every action cleanly, with icons for common ones

⌘K opens a compact popover at the palette's bottom right corner with every action for the selected row. It has its own search field, opens submenus such as Open With in place, and keeps rows clean by **omitting inline shortcut badges** inside the menu (keyboard shortcuts still work while the panel is closed and are listed under `?`). Common and important actions carry semantic icons, and destructive actions (such as `Uninstall`, `Clear History`, or `Delete`) sit at the bottom in red text with a red trash icon. ⌘K again closes it, and Esc leaves a submenu before it closes the panel.

The actions are the ones Raycast and Tinycast offer. Where the reference apps disagree on a key, bip follows Raycast, then Tinycast, then Vorssaint.

| Row | Enter | ⌘Enter | More actions |
| --- | --- | --- | --- |
| Any row in the main list | | | add to favorites `⌘F`, move a favorite `⇧⌘↑` `⇧⌘↓`, set a hotkey or alias `⇧⌘,`, copy its `bip://` link, hide from search `⇧⌘D`, reset its ranking |
| App | open | show in Finder | show info `⇧⌘I`, show package contents `⌥⌘I`, copy path `⌥⌘C`, copy name `⌃⌘C`, copy bundle id `⇧⌘C`, uninstall |
| Running app, also | | | hide `⇧⌘H`, quit `⌃⇧Q`, force quit `⌃⌥⇧Q`, restart `⌘R` |
| File or folder | show in Finder | open | open with `⌥⌘O`, Quick Look `⌘Y`, copy the file `⇧⌘C`, paste the file `⇧⌘V`, copy path `⌥⌘C`, copy name `⌃⌘C`, duplicate `⌘D`, share, open in the terminal, save as a quicklink, show hidden files `⇧⌘.`, move to Trash `⌃X` |
| Clipboard entry | paste | copy | paste as plain text `⌃⌘↵`, paste and keep open `⌥↵`, paste an image as PNG, edit, rename `⌘E`, pin `⌘.`, share, open `⌘O`, show in Finder `⇧⌘O`, Quick Look `⌘Y`, copy the text or QR code in an image, filter by type `⌘P`, delete `⌃X`, delete the last 5 minutes to 24 hours, delete all `⌃⇧X` |
| Answer | copy | paste | copy unformatted `⌥⌘C`, copy question and answer `⌥⇧⌘C`, put the answer in the search field, swap units, refresh rates, show history |
| Quicklink | open | copy link | open with `⌥⌘O`, edit `⌘E`, duplicate `⌘D`, pin `⌘.`, delete `⌃X` |
| Emoji | paste | copy | paste and keep open `⇧⌘↵`, paste or copy with a skin tone `⌥⌘V` `⌥⌘C`, copy the Unicode code `⌥⇧⌘C`, pin `⌘.`, set keywords `⌘E` |
| Script command | run | show in Finder | edit the script, copy path `⌥⌘C` |
| Dev server or process | open in the browser | copy address | stop, force stop |
| Card | press it | | the card's own actions, make larger `⌘+`, make smaller `⌘-`, move `⌥⌘←` `⌥⌘→` `⌥⌘↑` `⌥⌘↓`, settings `⇧⌘,`, remove `⌃X`, hide all cards |

A key in `[hotkeys]` wins over an action's key. On your Mac that matters once: ⇧⌘C opens clipboard history everywhere, so copying a file or a bundle id has no key there and stays in the panel.

Uninstall and delete all ask first. Uninstall moves the app to the Trash and leaves its support files. Raycast's AI chat actions are left out, because AI chat is not planned, and saving a clipboard entry as a snippet waits for snippets.

The kernel sends a row's actions along with the row, so Quickshell shows the same panel on Linux. The panel arrives in M1, and each kind of row brings its actions in the milestone that brings the row. Letter keys follow the current keyboard's Latin layout, so ⌘K works with the Russian layout on.

### Cards are interactive widgets in one row or two

Cards sit under the lens strip when the search field is empty and disappear with the first character you type. The default pair is **AI Limits Remaining** (`ai-usage/limits`, 8 columns) and **Keep Awake** (`keep-awake`, 4 columns), and any extension widget declaring `"launcher"` in `surfaces` can be placed alongside them. Every card shares the row height (`76 pt` in the V5 layout) on a 12-column grid (up to four cards per row, each 3–12 columns totaling at most 12 per row, one row by default unless you add a second). **Settings → Widgets** provides direct edge-drag resizing and drag-to-reorder on the grid alongside clean widget toggles. The bundled `ai-usage` extension refreshes `bip.state` and `bip.storage` every three minutes so the dials can show cached limits as soon as the palette opens.

You can press a card or a part of it with the pointer. From the keyboard, ↑ from the first result selects the cards, the arrow keys move between them, and Enter presses the selected one.

**Hide All Widgets** in a card's ⌘K menu sets `launcher.widgets_hidden` (boolean, default `false`). It leaves the layout intact and stops the launcher cards. **Show All Widgets** in the empty palette's ⌘K menu restores the same cards, order and widths. The visibility switch in Widgets controls the same setting. Removing a single card still edits `launcher.widgets`.

| Card | What it shows | What a press does |
| --- | --- | --- |
| AI limits | Codex and Antigravity side by side, with segmented dials showing **% remaining**, reset countdowns and weekly quota when available | click anywhere on a provider to open its website; `⌘1` opens Codex and `⌘2` opens Antigravity |
| Keep awake | toggle switch, active countdown, duration chips (`30m`, `1h`, `2h`, `4h`, `∞`), and `+30m` extend chip | toggles the session or sets/extends its duration directly from the card |
| Now playing (optional) | cover, title and artist | play or pause, previous and next; elsewhere on the card it opens the app that is playing |

Animations follow the system's Reduce Motion setting. A card's engine runs only while the card is on screen, so three cards cost three engines while the palette is open. The first spike measures that.

## Search: one ranker, and only files need an index

Your question was whether apps, settings and OS actions need an index like files do. They do not. Those sources total a few thousand items, so bip holds them in memory as a catalog and scores every item on every keystroke with a SIMD fuzzy matcher. Files are the one source too large for that, and they get the engine described in the next section.

| Source | Size | Lives in | Refreshed by |
| --- | --- | --- | --- |
| Applications | hundreds | memory | a watcher on the app folders |
| Running apps | tens | memory | OS notifications. Open windows join after M4, because reading their titles needs Accessibility |
| System settings panes | tens to hundreds | macOS: read from the system's settings extensions; Windows: built-in `ms-settings:` table; Omarchy: its menu file | app scan; app release; file change |
| System actions | 12 (locked M2/M4 macOS set) | built-in table per OS | app release |
| Script commands, quicklinks, snippets | yours | config folder | config reload |
| Extension commands | yours | manifests | extension reload |
| Calculator and conversions | computed | none | each keystroke |
| Clipboard, emoji | thousands | SQLite; built-in table | on change |
| Extension search providers | any | the extension | each keystroke, asynchronously |
| Files | up to millions | file index | filesystem events |

Every source implements one provider trait and feeds one ranker, so an app, a setting and a script compete in the same list under the same rules. A result's score combines match quality, a prior for its source, how recently and how often you picked it, and a memory of what you picked for this exact query before. The frecency and query memory live in one SQLite store that every source but files shares. fff keeps the history for files in its own LMDB database, because its scoring reads it there. If the third spike replaces fff, file history moves into the SQLite store.

The Mac catalog ranks an exact user alias first, then an exact name, a prefix, a word start, a substring and a fuzzy match. It also reads localized control titles from the system panes' `.searchTerms` resources, with English as a fallback. A control needs a literal match, from the third character unless the title is shorter. At equal match quality a pane's own name beats a control in another pane. Each pane appears once. A result like **Lock Screen › Start Screen Saver when inactive** opens the pane, without changing the control or running the Lock Screen action.

Add `settings` or `system settings` before or after a Mac pane or control name to distinguish it from an app or action. For `lock screen settings`, only the pane can match the shorter `lock screen`. Bip still checks the full phrase against the catalog, including aliases and Bip's own settings pages, such as `Widget Settings`.

A wrong keyboard layout does not get in the way. With the Russian layout on, typing "safari" produces `ыфафкш`. fff does not handle this: its matcher finds nothing for that text, even with two typos allowed. Bip therefore scores two forms of what you type, the text itself and the same keys read on a US layout, and keeps the better one. It takes the key positions from the layouts you have switched on, so this is not limited to Russian, and a Russian name still matches as typed.

The catalog uses `neo_frizbee`, the MIT matcher inside fff, so apps and commands get the same typo tolerance as files. I ran version 0.13.3 on the names of 112 apps on this Mac. The translated text found Safari first, it still did with a typo on top (`ыфакфш`), and each match took under 0.1 ms.

Files also appear in the main list: up to five, below the apps and commands, from the third character on.

A keystroke is answered in two steps. The catalog answers synchronously inside the TSX call, so its rows are on screen in the same frame. Slower sources (files, currency rates, extension providers) stream in behind a generation number, and anything that arrives for an old query is dropped. Late results never move the row under the selection.

The budgets below are targets. M1 must measure all of them except file results, which M2 measures:

| Moment | Target |
| --- | --- |
| Hotkey to palette visible | 50 ms; the window is created at launch and only shown |
| Keystroke to catalog results | 8 ms, one frame at 120 Hz |
| Keystroke to file results | 30 ms at the 95th percentile |
| CPU at rest | 0% |
| Memory at rest, without the file index | 150 MB |

## File search uses fff-search, with four additions

`fff-search` wins the comparison you asked for on the grounds that matter for bip: it is a published Rust crate under MIT that builds on all three OSes, where Tinycast's index is Swift, uses Darwin-only calls and is AGPL. It also matches better. Tinycast requires every term to be a substring of the name and ranks with fixed bonuses; fff tolerates typos and learns from what you open.

| | Tinycast | fff-search 0.12 |
| --- | --- | --- |
| Platforms, license | macOS, AGPL-3.0, Swift | macOS, Windows, Linux; MIT; Rust |
| Matching | substring, all terms | SIMD fuzzy, 2 to 6 typos |
| Ranking | fixed bonuses, location prior | frecency, query memory, filename bonus |
| Query syntax | words, `/` paths | `*.rs`, globs, `!exclude`, `/dir/`, `type:` |
| Content search | none | plain, regex, fuzzy |
| Whole home folder | designed for it | refuses unless `enable_home_dir_scanning` is set |
| Memory | about 9 bytes per entry, memory-mapped | 48 bytes per file plus paths, in RAM |
| Restart | replays filesystem events since it quit | rescans; snapshot optional |
| Its own numbers | 845k entries in 5.2 s; queries 0.3 to 2.7 ms | "sub-10 ms" per query on 500k files |

Tinycast has the better index for a whole disk, and fff's README says "FFF is scoped to one repository". Bip therefore adds four things around fff, behind a `FileSearch` trait so the engine can be swapped:

1. Launcher excludes. fff's default walker skips dotfiles outside git and ignores custom rules unless built with its Zig-based walker. Bip either builds with that walker or upstreams a patch, then ships Tinycast-style defaults: app bundle contents, photo libraries, caches, `node_modules`. Hidden files such as `.zshrc` stay out, inside git folders too, unless you set `hidden = true` or show them from ⌘K.
2. Warm start. Bip saves fff's base snapshot on exit, loads it at launch, and rescans in the background to catch what changed while it was not running.
3. Linux watch limits. fff registers one inotify watch per directory. Bip compares the directory count with the system limit and falls back to periodic rescans.
4. A launcher re-rank. Bip adds a location and file-kind prior on top of fff's score, and merges results when several roots are indexed.

`[files].roots` is opt-in and defaults to empty (`[]`) on first launch so macOS TCC prompts for Desktop, Documents, and Downloads never ambush the user unexpectedly on launch. Settings provides a one-click **Add Home (`~`)** button alongside custom folder and drive entries in `roots`. Enter shows a file in Finder and ⌘Enter opens it. `enter = "open"` swaps the two. The **Files** lens (and **Search Files**) uses a **64% wide results list** (so long filenames and deep paths fit cleanly, with file sizes right-aligned) beside a **36% compact preview rail** showing a snippet/thumbnail, `Kind`, `Modified`, and a single **`Quick Look`** button (`⌘Y`), with a clear `In: <root> ▾` scope picker in the search bar.

The third spike measures fff on your real home folder: index time, resident memory and 95th-percentile query time at your actual file count. Nobody has published those numbers for a home folder. Index time and memory have no limit for now, so you choose from the numbers. If you choose against fff, bip builds a compact name index in Tinycast's style with the same fuzzy matcher (`neo_frizbee`), which keeps the ranking and the trait unchanged.

## Hotkeys are one table, and ⌥1 keeps the behavior you have

Every global binding is one line in `[hotkeys]`. The right-hand side names what runs: `bip.toggle`, `app:<bundle id>`, `cmd:<script>`, `ext:<extension>/<command>`, or the id of any palette command, such as `clipboard.history` or `cleaning.start`. The example in the configuration section is your four current Tinycast bindings, read from its preferences on this Mac: ⌘Space for the palette, ⇧⌘C for clipboard history, ⌥1 for Rex and ⌥2 for your Helium command.

Bip ships with no keys of its own, as Tinycast does. The first run asks for the one that opens the palette. Any other row gets a key either from ⌘K or directly in **Settings → Hotkeys** (inline click-to-record hotkey pills, inline aliases, searchable **+ Shortcut** target picker, and **+ Command** editor), which records the chord, warns when another binding has it, and writes the line into this table.

An app hotkey does what Tinycast's does. Its source states the rule in one comment: "Focus the app if it isn't frontmost, hide it if it is, launch it if it isn't running." Bringing the app forward goes through the same call as a Dock click, so a hidden app unhides and an app with no windows opens one. It does not cycle windows. `bip.toggle` opens the palette on the display under the pointer, which is Tinycast's default. Wayland does not tell a program where the pointer is, so on Linux it opens on the display the compositor reports as focused. Quickshell has that for Hyprland as `Hyprland.focusedMonitor`; M6 settles the other compositors.

The kernel registers hotkeys through its platform trait, so reloading TSX never drops one, and editing the table re-registers only the lines that changed.

| OS | Mechanism | Limits |
| --- | --- | --- |
| macOS | Carbon `RegisterEventHotKey` | No permission needed. The key is consumed system-wide, so ⌥1 stops typing its character while bound. macOS 15.0 refused Option-only hotkeys; Apple reversed that in 15.2. |
| Windows | `RegisterHotKey` and a low-level keyboard hook for Win chords and conflicts | The hook is refreshed on foreground changes. Secure desktops and system security shortcuts are outside its reach. |
| Linux, Hyprland | Quickshell's `GlobalShortcut` under the app id `bip`, one per line of `[hotkeys]`, and a Lua file bip writes that binds each key to it | The shortcut protocol registers a name, not a key, so Hyprland's config must load bip's file: one line you add once. Hyprland 0.55 and later only, because bip writes Lua. |
| Linux, elsewhere | the GlobalShortcuts portal where the desktop has one (KDE); otherwise a key binding in the compositor's own config that calls `bip run <action>` | The desktop may ask you to confirm or rebind a key. Whether the portal accepts a daemon with no window is not verified, and the compositor binding is the fallback. |

A key that cannot be registered stays in the file, and both the settings window and a toast say that it failed. On macOS a registration can succeed while another app keeps the key, so M1 first tests which kind of registration tells bip about it. `bip config check` rejects two spellings of the same chord. macOS gives ⌘Space to Spotlight until its shortcut is turned off in System Settings. Yours should already be off, since Tinycast answers ⌘Space today, and bip's first-run screen links to that setting for a new machine.

Tinycast's modifier-only bindings, double taps and hyper key need an event tap and the Accessibility permission. They come after M4.

## Clipboard history is captured by the kernel and pasted into the app you came from

Clicking a row selects it for preview without writing to the clipboard or pasting. Enter hides the palette before pasting. ⌥Enter pastes and keeps it open.

Clipboard and Search Files preview the first 16 KiB of a selected UTF-8 text file, marking longer previews as truncated. The kernel reads the current file on demand, without indexing or saving its contents. Markdown files and recognizable Markdown snippets copied as text render with formatting, without loading images or interpreting embedded HTML. Other text files keep their literal formatting. Folders, binary or unreadable files, and groups of copied files keep their icon or path preview. Pasting a copied file still pastes the file reference.

Once you have opened clipboard history and allowed it, the kernel watches the clipboard from every launch, whether or not any window is open, and stores every format the source app offered, as Raycast does. The list sorts entries into text, links, emails, colors, images and files, and several files copied together are one entry. `clipboard.history` opens it as a palette view with its own hotkey, and a pane beside the list previews the selected entry. Enter pastes into the app you were in with the original formatting, ⌘Enter only copies, and [⌘K](#k-shows-every-action-with-raycasts-keys) has the rest. Copying something that is already in the history moves the old entry to the top. A pinned entry keeps its place. History starts empty: bip imports nothing from Tinycast.

| OS | Sees a copy by | Pastes by | Gap |
| --- | --- | --- | --- |
| macOS | reading the pasteboard's change count twice a second | posting ⌘V to the previous app | pasting needs Accessibility |
| Windows | `AddClipboardFormatListener` | refocusing the previous window, then `SendInput` Ctrl+V | cannot paste into elevated windows |
| Linux, X11 | selection-change events | a synthetic key event | none known |
| Linux, Wayland | the data-control protocol (KWin 6.7, Hyprland, Sway, niri, COSMIC) | on Hyprland, its own key dispatcher; elsewhere it depends on the compositor | GNOME has no data-control, so bip cannot capture in the background there, and there is no common way to send a paste |

Privacy rules run before anything is stored. Bip skips a copy that the source marked as concealed, transient, auto-generated, or sensitive (`org.nspasteboard.ConcealedType`, `org.nspasteboard.TransientType`, `org.nspasteboard.AutoGeneratedType`, `com.apple.is-sensitive`, `com.agilebits.onepassword` on macOS; `ExcludeClipboardContentFromMonitorProcessing` on Windows; `x-kde-passwordManagerHint` on KDE), and any copy made while an app in `ignore_apps` is frontmost. That list starts with Passwords, Keychain Access, and 1Password (desktop and Safari extension). Bip never reads item data, modifies, or clears the system pasteboard for skipped copies, so passwords remain pasteable repeatedly until overwritten by another copy or cleared by the password manager. Bip tags its own writes so a paste from history is not captured again.

macOS now guards the clipboard itself. Apple's documentation says the default for the general pasteboard "is to ask upon programmatic access", and a clipboard history reads it without a paste by design. So the first time clipboard history is used, bip checks the pasteboard's `accessBehavior` and, unless it is already "always allow", explains the alert and opens the setting where you allow bip for good. Your Mac runs macOS 27.3. I did not test which read triggers the alert: the change count, the type list, or only the data.

On Hyprland bip sends the paste through the compositor's key dispatcher. Omarchy's source explains why a virtual keyboard will not do: the modifier you are still holding "merges into the injected chord".

History lives in SQLite in the data directory, with a trigram full-text index for search and images as files beside it. That index needs three characters, so a shorter search reads the text itself. The store is not encrypted: your disk encryption and file permissions are what protect it. Text inside images is not read or indexed. The ⌘K action that copies text from an image reads that one image when you pick it. When bip cannot paste, because the permission is missing or the target app is gone, it leaves the entry on the clipboard and says so.

A copied file has no size limit, because the clipboard and the history hold only a reference to it: a 100 GB file costs the same as a 1 MB one. If the file is later moved or deleted, its entry says so and cannot be pasted. Copied text and images are different, since their full content sits in memory and then on your disk. For those `max_item` is 1 GB, far above any screenshot, and it exists so that one huge copy cannot exhaust memory. A larger copy still pastes as usual and only stays out of the history.

You choose how long history is kept, in the settings window or with `keep` under `[clipboard]`: `1d`, `3d`, `1w`, `2w`, `1mo`, `3mo`, `1y` or `forever`. The default is `forever`, which is how your Tinycast is set, so the settings window shows how much disk space the history takes. A month is written `mo` because `m` means minutes everywhere else in the configuration, and it counts as 30 days. Bip deletes an entry, with its image, once it is older than the limit, so choosing a shorter time deletes older entries at once. Pinned entries are never deleted by age.

## Calculator and conversions answer in the first row

Typing `120 usd in eur`, `10kg + 500g` or `2^32` puts the answer in the first row. Enter copies it, ⌘Enter pastes it, and each answer is kept in a calculator history. The calculator is built the way Tinycast's is: one engine of bip's own, in `crates/bip-calc`, that answers every kind of question. It has no clock and no network. With each call the kernel hands it the current time, your time zone, the rate table, your region's currency and your number format, so every answer can be tested with fixed inputs. A query passes through an ordered list of grammars and the first one that answers wins: date facts, date and time phrases, time zones, number bases, arithmetic on quantities with units, unit conversion, currency conversion, percent phrases, and then the rarer ones. [The reference notes](reference/tinycast.md#calculator-and-conversions) give the order and what each stage reads.

Numbers are 64-bit floats, as in Tinycast. An answer shows at most ten significant digits, grouped in threes, and switches to exponent form above 2^53, where a float no longer holds every whole number. A result that overflows shows no answer. That bounds both what a keystroke can cost and how long an answer can be, so the engine needs no time limit and never hides a long result. The price is that whole numbers above about 9 × 10^15 are approximate.

The engine reads and writes numbers in one English form. The kernel rewrites what you type from your region's format before the engine sees it, and rewrites the answer back for display, so no grammar knows about decimal commas. Half-typed input shows nothing, an expression that ends in an operator keeps the last answer on screen, and only a real mistake, such as adding kilograms to meters, shows an error.

An ISO date prefix such as `2024-02-` belongs to the calendar even if the day is missing or impossible. `2024-02-30` stays quiet; `2024 - 02 - 30` still subtracts. Chained shifts run left to right, so January 31, 2024 plus one month twice lands on March 29. Calendar days preserve wall time, while hours count elapsed time across daylight saving changes. `2 weeks from today` shifts the local date by 14 days. `weeks until` counts signed whole seven-day periods, dropping any remainder.

Arithmetic reads each base literal separately (`0x10 + 0b11` is 19). Base conversions decline inputs or intermediate values outside the exact integer range through 2^53, including grouped numbers. Descending measures of the same kind form one quantity before a sign or multiplication applies: `-5 ft 9 in` is −69 inches and `2 * 1 hr 30 min` is three hours. Swap uses the original amount from a single conversion and appears only if the reverse also parses as a valid conversion.

Tinycast's engine itself cannot be taken. It is 9,500 lines of AGPL Swift with its own unit, currency and country tables, and its rates come from the author's server at `tinycast.dev`. Under the MIT license from [decision 1](#decisions-you-made), bip writes the engine from the reference notes and rebuilds each table from a public source: units from the SI definitions, currency codes and names from ISO 4217 and CLDR, and time zones from the IANA database. Unit definitions from `fend-core`, an MIT calculator crate, may be adapted. The first version covers arithmetic, units, currencies, percent phrases, date math (`days till 9 april`) and time zones (`5pm london in sf`). The rarer grammars, such as loans and statistics, are added by use.

Use names or symbols for time from femtoseconds to fortnights, length, area, mass, volume, temperature, speed, pace, frequency, energy, power, pressure and angles. `1 second to microseconds` gives `1,000,000 µs`; `us`, `µs` and `μs` all work. Kitchen measures use US liquid volumes. `cup` is a measure and `CUP` is the Cuban peso. A thermochemical calorie (`cal`) is 4.184 J, a food Calorie (`Cal` or `kcal`) is 1,000 cal, and horsepower is mechanical. Power times time gives energy: `3 kW * 30 min in kWh` gives `1.5 kWh`.

Storage and transfer rates distinguish bits (`b`) from bytes (`B`). Decimal prefixes use steps of 1,000 (`KB` through `TB`), binary prefixes use steps of 1,024 (`KiB` through `GiB`). `100 Mbps to MB/s` gives `12.5 MB/s`. Divide a file size by a transfer rate to get the time, or by a duration to get the rate. Swap keeps the case of each symbol.

An amount with no target, such as `100 usd`, is converted to the currency of your Mac's region. Yours is Uzbekistan, so the answer is in UZS, and `currency` under `[calculator]` changes it. An amount already in that currency is converted to USD, as in Tinycast. With an explicit currency, `k` means a thousand: `260k rmb`, `260krmb` and `260,000 CNY` are the same amount. `260K` alone is Kelvin, and whole names such as `kg` and `KZT` take priority. A symbol and a code must agree: `$1,000 USD` works and `$1,000 EUR` stays quiet.

For a tip, Bip follows the owner's [Raycast examples](reference/raycast.md#calculator): `15% tip on $8` is the total, 9.20 USD. `15% of $8` is the tip alone. `split 3` divides the completed bill, including any tip or discount, before rounding. It keeps the original currency unless you request another. Pace accepts minutes, minutes:seconds or seconds per mile or kilometer and converts to and from speed. Time divided by distance gives pace; pace times distance gives time. Musical notes use equal temperament with A4 at 440 Hz. `weeks left in this year` counts whole seven-day periods after today in the supplied time zone.

On macOS, `今は今 in english` or `"good night" into french` asks for an inline translation. Site shortcuts and calculator answers take priority. The kernel recognizes the suffix, then uses Apple's installed translation models on a worker. No query goes to a web service. The translation replaces the pending row only while the request is current. Return copies it and ⌘Return pastes it. Translations stay out of calculator history. `tr` remains a separate, explicit web shortcut.

The kernel fetches exchange rates at most once a day, caches them on disk so the last snapshot answers offline, and hands the table to the engine with each call. Fiat rates come from Frankfurter, an open-source service that needs no key and blends central banks' published rates. The European Central Bank's list alone would not do: it has about 30 currencies, and UZS and KZT are not among them. I called Frankfurter on 2026-12-21 and it returned USD to UZS, KZT, RUB and EUR.

Crypto rates come from the `currency-api` project's daily files, fetched by date with its mirror as the fallback, because its `latest` address can be cached for a week. Just after midnight UTC, both hosts can return 404 before the day's file is published. Only then does bip ask for the previous day. It checks the date inside each file against the date it requested. That project names no source for its numbers, so crypto answers are approximate. Both sources are set under `[calculator]` and can be replaced.

## The rest of Tinycast becomes catalog entries, extensions, or is left out

| Tinycast feature | In bip |
| --- | --- |
| Apps, learned ranking | M1, in the catalog |
| Script commands with arguments | M1 |
| System Settings panes, system actions, favorites, aliases | M2, in the catalog |
| Quicklinks with placeholders, site shortcuts, emoji picker | M2 |
| "Use … with" rows when nothing matches | left out, because you want bip to just say so |
| Deep links | M2, as `bip://`, with a question before a link acts outside bip |
| Launcher widgets, AI usage | the row and AI limits in M3, keep awake and now playing in M4; weather, clocks and processor load as extensions, if you want them |
| Snippet expansion while typing, window management, menu bar search, window switching by search | after M4; each needs Accessibility |
| Notes, calendar, camera, dictionary, Apple Shortcuts | as extensions, if you want them |
| AI chat, quick actions, dictation, MCP, iCloud sync, Raycast import | not planned |

A `bip://` link can come from a web page, so it does not run the way a hotkey or the `bip` command does. A link that only opens a bip screen opens it at once. A link that carries text or arguments, or that acts outside bip by running a script, opening an app or triggering a system action, first shows what will run. The choices are Cancel, which Return picks, Run Once, and Always Allow, which remembers that command with that exact input.

App discovery differs per OS and is one platform trait. On macOS bip scans the application folders one level deep, including the system volume path where Safari lives, and watches them for changes. On Windows it reads the shell's Apps folder, which lists both classic and packaged apps. On Linux it reads `.desktop` entries across the XDG data directories, including Flatpak's exports.

System actions are a built-in list per OS. For macOS, the complete locked M2/M4 set consists of 12 actions: `lock`, `sleep`, `restart`, `shut-down`, `log-out`, `toggle-appearance`, `toggle-bluetooth`, `mute`, `hide-others`, `eject`, `empty-trash`, and `quit-all`. `restart`, `shut-down`, `log-out`, `empty-trash`, and `quit-all` ask "are you sure?" first, from a hotkey too, and `confirm` under `[actions]` changes that list. `sleep` does not ask. On macOS, Bip locks the screen and toggles Bluetooth through private system calls, which is part of [decision 3](#decisions-you-made).

## Keep awake matches Vorssaint, and closed-lid mode costs one admin prompt

Bip carries every control on the Vorssaint panel in your screenshot, plus the ones behind its settings. A session starts from the palette (`keep awake 2h`), its card, a hotkey, the island or `bip keep-awake 2h`. Without a length it runs until you stop it.

| Control | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Sessions of 15m, 30m, 1h, 2h, 4h, 8h, until stopped, or until a clock time; extend a running one | yes | yes | yes |
| Allow the display to sleep | yes | yes | yes |
| Start a session when bip opens | yes | yes | yes |
| Automation: external display connected, on power, chosen apps running; any or all; delay after unplugging; pause while locked | yes | yes | yes |
| Stop below a battery level, 20% by default | yes | yes | yes |
| Stop a closed-lid session when the Mac runs hot, on by default | yes | decided in M5 | decided in M6 |
| Move the pointer slightly every few minutes | yes, needs Accessibility | yes | X11 yes; Wayland depends on the compositor |
| Keep going with the lid closed | yes, one admin prompt | by setting the power plan's lid action to do nothing | yes on systemd |
| Turn the built-in display off while the lid is closed | yes | decided in M5 | decided in M6 |
| Tray icon while a session runs (countdown for timed sessions, monochrome icon-only for automatic sessions, hidden when off), with remaining time in the island | yes | yes | yes |

The basic session is one OS call. On macOS it is a power assertion against idle system sleep, plus a second one against display sleep unless the display is allowed to sleep. On Windows it is a power request, and on Linux a systemd-logind inhibitor lock. A session's end is an absolute time that the kernel also checks on wake and on unlock. A manual session is saved and resumes after bip restarts, without closed-lid mode if bip crashed; an automatic one is not saved.

A session also starts by itself when the charger is in, when an external display is connected, or while an app you chose is open. Any one of these is enough, each has its own switch, and the app list is empty until you add an app. In Vorssaint all of this is off by default, so expect a difference: whenever the charger is in, the Mac stays awake. Whether that holds with the lid closed depends only on the `lid_closed` switch, which treats automatic sessions and the ones you start the same. Once you unplug the charger and the display, the session ends, and a Mac whose lid is shut goes to sleep.

Automation follows Vorssaint's rules. Stopping an automatic session by hand suppresses automation until its conditions clear or you change the rules. The kernel saves that, so a restart does not turn keep awake back on. A timed manual session that runs out while the conditions still hold hands over to an automatic one. With the power rule on, an open-ended manual session that has seen power ends after the unplug delay. A timed one keeps its end. Automation never starts a session that the battery limit would end at once.

On this Mac, the signed prototype held one idle-system assertion and added a display assertion only when requested. A one-minute timer resumed after the app was killed with 57 seconds left and released its assertion at the original deadline. An extension's hold also released when the extension was disabled. These checks did not switch off lid sleep.

The lid is different, because a power assertion does not cover it. Apple's documentation says the system "may still sleep for lid close", and the only mechanism the research found is `pmset disablesleep 1`, which needs root and switches sleep off for the whole system until it is switched back. Bip does what Vorssaint does: one admin prompt installs a sudoers rule that lets your user run exactly two commands, `pmset disablesleep 1` and `pmset disablesleep 0`, and bip checks the file with `visudo` before it trusts it. After that the toggle needs no password. The planned setup can prompt when you turn the switch on or start a session yourself. Until then an automatic session runs without closed-lid mode.

Currently, only **Set Up…** in Keep Awake Settings requests this approval. Starting a timer, including from a hotkey, never prompts. When the prompt ends, Bip brings the same Settings window back to the front if the Keep Awake page is still open and visible. The packaged helper checks Bip's own rule before each change and restores sleep if the kernel exits or stops checking in for ten seconds.

With system sleep disabled the built-in display can stay lit inside the closed Mac. `display_off_when_lid_closed`, on by default, turns it off while the session keeps running, and opening the lid brings it back. Vorssaint has the same switch, off by default, and does it by setting the brightness to zero.

Bip first puts the display to sleep, which needs no password, and checks that it did. If the display is still on, bip sets its brightness to zero as Vorssaint does and restores the old value when the lid opens. With an external display connected bip uses only the brightness, because display sleep would turn that display off too. If something wakes the built-in display while the lid is still closed, bip turns it off again.

On this MacBook on AC with no external display, the signed prototype ran for 151 seconds with the lid shut. The largest gap between samples was 1.011 seconds. The panel slept by the second sample without a brightness change. Six seconds after Stop, `pmset` recorded software sleep requested by the guard. Opening the lid woke the Mac at the original brightness. Without the session, closing the lid sent the Mac to sleep immediately.

In a separate test with the lid open, `pmset` reported `SleepDisabled 0` 51 ms after the app was killed. The next launch resumed the ordinary session with closed-lid mode withheld. A manual start rearmed it.

M4 still needs to check the idle timer with the lid open. If macOS's timer does not run while system sleep is disabled, bip turns the display off itself after the idle time set in System Settings.

`display_may_sleep` only lets macOS's own timer run, and that timer can be set to Never. The switch then does nothing, so bip says so in a line under it, wherever the switch appears: "macOS never turns the screen off on the charger. Set a time in Lock Screen settings." A button beside the text opens that page. The line names the power source that is set to Never, and it goes away once both have a time. The kernel reads the two timers with `pmset -g custom`, which needs no permission, each time the switch is shown.

A Mac that cannot sleep in a closed bag is the one dangerous state in bip, so five guards surround it:

- Bip writes a marker before it disables sleep and removes it after it restores sleep. A marker found at launch means the last run died. Bip then turns sleep back on if it is still disabled, and keeps closed-lid mode off, even with `lid_closed = true`, until you turn it on or start a session yourself.
- The lid guard, a small process started with the mode, waits for the app to exit for any reason and restores sleep, and the brightness if bip had set it to zero. It leaves the marker for the next launch. Vorssaint restores only at its next launch; the guard closes that gap. The guard runs in a session of its own, because launchd kills the process group of a job that dies.
- The battery limit ends a closed-lid session like any other.
- Heat ends one too. The battery limit never fires on power, so a Mac charging from a power bank in a bag would otherwise stay awake. macOS reports how hot it runs in four steps, through a public call that needs no permission (`ProcessInfo.thermalState`); on this Mac it answered "nominal". When it reaches the third step, "serious", while the lid is shut, bip ends the session and restores sleep, and a notification says why. `stop_when_hot = false` turns this off. It never acts with the lid open, so a Mac that runs hot while you work keeps its session. The cost is that a heavy job on a desk with the lid shut can be stopped the same way.
- Whichever of the two restores sleep, bip or the guard, also puts the Mac to sleep if the lid is already shut, unless macOS would keep it awake anyway, as it does with an external display on power. Vorssaint's source explains why this is needed: macOS looks at the lid only when it opens or closes, so a lid shut during the session "is never looked at again".

This has a cost: if bip crashes during an overnight job with the lid shut, the Mac sleeps and the job stops. You chose that over resuming the session, because a closed Mac may be in a bag.

Two limits on the other systems are real. On Windows laptops with Modern Standby, the system ends a power request five minutes after the sleep timeout while on battery, so a session there is only reliable on power. On Linux, GNOME and KDE hold their own lid lock, and whether bip's lock is enough beside theirs is not verified.

## Cleaning mode locks the keyboard in the kernel; five Escapes or a click unlock it

Cleaning mode starts the way you described: open bip, type `cleaning mode`, press Enter, or bind `cleaning.start` to a hotkey. It behaves like Vorssaint's. Every display goes black behind a panel that says the keyboard is locked, shows five progress dots and an Unlock button, and covers every Space and full-screen app. An option keeps the screen visible and shows a small panel in a corner instead.

The lock swallows key presses, modifier changes, scrolling, trackpad gestures and the media, brightness and volume keys. Pointer movement and clicks still work, as in Vorssaint, because the Unlock button needs them; with the screen blacked out they can only land on bip's own overlay. Pressing Escape five times, each within six seconds of the last, unlocks it, and any other key resets the count. There is no timeout.

The lock fails open, never shut. Bip checks before locking that it has the Accessibility permission for the entire Mac, and refuses to lock without it. A grant for chosen apps only is not enough, as [the permissions section](#permissions-are-requested-when-a-feature-is-first-used) explains. If the OS disables the event tap, bip re-enables it or unlocks. Switching users ends the lock. The tap and the Escape counter run on a kernel thread, so a stalled or reloading UI cannot take the exit away.

| OS | How input is blocked | What still gets through |
| --- | --- | --- |
| macOS | an event tap at the HID level that drops events; needs Accessibility | keys typed while another app holds Secure Input, so bip refuses to lock then; whether the power button and Touch ID are blocked is not verified |
| Windows | a low-level keyboard hook that drops keys, under a topmost full-screen window | Windows keeps Ctrl+Alt+Del for itself; a hook that responds too slowly is removed by the system, which also fails open |
| Linux, X11 | a keyboard grab | none known |
| Linux, Wayland | a layer-shell surface with exclusive keyboard focus, plus the shortcuts-inhibit protocol, both through Quickshell | the power button and the lid, which logind handles. The compositor may keep some of its own shortcuts, and whether Hyprland's inhibit stops binds marked `locked`, as Omarchy's media keys are, is not verified |

## Volume mixer: taps on macOS, sessions on Windows, streams on Linux

The mixer lists each app that is playing or holding an audio connection, with a slider, a mute button and a marker for apps playing now, above a master slider and an output device picker. It opens as a palette view and can be placed as a widget in the launcher or island. An app's volume lasts until the app quits. The next time it opens, it is back at 100%.

| OS | Mechanism | Range | Needs |
| --- | --- | --- | --- |
| macOS 14.4 and later | Core Audio process taps: bip taps the app, mutes its original output, and replays it at the chosen gain through a private aggregate device | 0 to 200% | the System Audio Recording permission |
| Windows | each audio session's own volume control (WASAPI) | 0 to 100%; Windows has no native boost | nothing |
| Linux | per-stream volume over the PulseAudio protocol, which PipeWire also serves. The `pulseaudio` crate speaks it in pure Rust, so the daemon links no C audio library | above 100% allowed | nothing |

The macOS design is Vorssaint's, and the open-source FineTune uses the same one. An app whose slider you never moved is not tapped at all, so the mixer costs nothing until you use it. An app you bring back to 100% while it plays keeps its tap until it goes quiet or you reset it, because dropping a tap in the middle of playback cuts the sound for a moment. The slider is squared into gain, so 200% is four times the level, and boosted audio passes through a lookahead limiter because hard clipping crackles. Helper processes are grouped under the app that owns them.

Four cautions come from Vorssaint's source. Pro audio apps such as Logic and Ableton are never tapped, and neither is Zoom. Discord and Teams are skipped until you allow each one, because they keep their own sound out of a screen share, and sound that bip replays would be shared. On an output with more than two channels, such as a TV over HDMI, a tap delivers the app too quietly, so bip corrects the level. After two failed attempts to tap an app, bip leaves it alone, so a failure can never keep an app muted. Per-app output routing, which Vorssaint also has, comes after the first version.

Four more limits come from other apps built on taps:

- macOS shows its audio-recording indicator in the menu bar while any tap runs. That is one more reason to tap only the apps you adjust.
- A tap made without the permission succeeds and delivers silence. Bip's taps mute the original, so bip confirms the permission before it creates one.
- The private device must enable only the tap's input stream. Left as it comes, it also opens a headset's microphone, and Bluetooth headphones drop to call quality.
- Bluetooth adds delay. FineTune documents about 10 to 13 ms on wired and built-in outputs, but an open issue there collects reports of about half a second on Bluetooth, enough to break lip sync. A headset also changes sample rate when a call starts, so bip rebuilds its taps on every device or rate change.

The fifth spike measures the delay on your built-in speakers and on your Bluetooth output. The delay has no limit for now. You decide from the numbers whether sliders work on Bluetooth outputs, or stay at 100% there and say why.

### When headphones disconnect, bip pauses what is playing

When the sound switches from headphones to the speakers, the kernel mutes the speakers at once and asks the app that is playing to pause. If nothing plays after that, it restores the speakers' volume. If something still plays, because the app ignored the request or a second app was playing too, the speakers stay muted and a message offers Unmute. You may still hear a fraction of a second, because macOS reports the switch after making it. Bip saves the speakers' volume and mute state before it changes them. If it crashes in between, the next launch offers to put them back and does not unmute on its own, because something may still be playing.

macOS has no public call for this. Its now-playing service is private, and since macOS 15.4 an ordinary app cannot read it. Apple's own `osascript` still can: on this Mac it returned the playing app and its state in 0.06 s. Bip reads through it and sends a pause. It never sends the play/pause key, which would start an app that was already paused. I have not tested whether macOS accepts the pause. The fifth spike does, and if it fails, muting remains. The same service feeds the now-playing card and the island. Windows and Linux have public ways to pause, the media session API and MPRIS.

## App switcher: every app that has a window, with pictures

Bip takes over FinderTab's job and goes further. Every ⌘Tab opens bip's switcher, with one entry per app and pictures of that app's windows. An app with no open window is left out. Minimized windows, hidden windows and windows on other Spaces count as open, so an app you hid with ⌥1 stays in the list.

`window_pictures = false` shows icons only, and `hide_apps_without_windows` takes `all`, `finder` or `none`. With pictures off and `none`, bip installs nothing and macOS's own switcher runs. With pictures off and `finder`, bip does what FinderTab does today: it steps in only when Finder has nothing but the desktop.

The switcher uses zero chrome: a floating Liquid Glass tray containing only the live window picture cards (with app icon, app name, window title, and an amber focus rim). There are no header or footer bars, counts or shortcut legends. The current window sits at the left, followed by the most recently used other eligible app, then the remaining apps in launch order. The cards stay put until the switcher closes.

A fresh `⌘Tab` selects the previous app, returning to the window you left when it is still open. With no previous app, `⌘Tab` steps forward from the frontmost app; `⇧⌘Tab` starts one slot back. While holding `⌘`, press Tab, Shift-Tab or the arrow keys to cycle in tray order. Release `⌘` or press Return to switch, press Escape to cancel, or click a picture to focus that window. While another app holds Secure Input, bip gives ⌘Tab back to macOS, because an event tap sees no keys then.

With Screen Recording, bip opens with the last previews for those windows and refreshes them in place. It keeps up to 48 thumbnails in memory and captures only when the switcher is in use. When a visible card has no cached picture, bip gives it up to 120 ms to load before showing the tray. The large centered icon is a fallback for unavailable pictures, never a loading indicator.

The fourth spike chose a session event tap and ScreenCaptureKit on macOS 27.3.1. The native shortcut stayed enabled across ten physical presses and worked on the first press after a forced exit. The public capture API showed all four test windows, including one on another Space. How often macOS repeats its consent prompt remains unknown.

**While the switcher is on and bip is running, ⌘Tab is bip's, and in every other case it is macOS's own.** The tap ends with its process. Bip never disables the symbolic shortcut. Without Screen Recording, the switcher shows app icons and window titles only.

## Dynamic island: activities that need you, and modules that follow the front app

The island is a panel that sits on the notch, above the menu bar, on every Space. NSH reports the notch rectangle in `displays().cutouts`, and its `aboveDock` window level maps to the status-window level, which its source describes as "above the Dock and the menu bar". On a display without a notch, and on Windows and Linux, the island is a pill at the top center of the screen. With several displays it sits on the built-in display's notch, and on the main display while the lid is shut.

The island's window is transparent and as large as the island when expanded, so expanding it resizes no window. NSH's `pointerEvents: "box-none"` makes the window take clicks only on its views and pass the rest to whatever is below, so the empty area never takes a click meant for the menu bar. On a notch the window stays even when the island shows nothing, with one invisible view exactly over the notch, so that resting the pointer there or dropping a file on it still works. That takes no click from anything else, because nothing can be drawn under the camera. On a display without a notch the window is hidden while there is nothing to show, since an invisible view there would take clicks meant for the menu bar. The attribute needs `overlay` in the `windows` capability of bip's `nsh.json`. Declaring any capability there turns off the ones not listed, so the file lists everything the shell uses.

While an app is in full screen on the island's display, the island is gone completely. That covers macOS's full-screen spaces and also games and players that draw their own full screen. A message that is still current appears when you leave, and [a sound](#menu-bar-icon-updates-and-sounds-stay-out-of-the-way) still tells you that an agent finished or needs you. NSH documents that a window like this shows over another app's full-screen space, so bip has to hide it itself.

Resting the pointer on the island for a quarter of a second opens it, and it closes shortly after the pointer leaves. Passing over it on the way to the menu bar does not open it, and short passes do not add up. These are Vorssaint's timings. NSH's source tracks hover while the app is inactive, and the first spike confirms it. A click opens it at once. With `open_on = "click"` that is the only way, and the island stays open until you click somewhere else.

During that quarter second the trackpad builds up to the opening: three light ticks, each sooner after the last, then a firmer one as the island opens. macOS offers three fixed haptic patterns and no strength control, so the build-up is in the rhythm. If the ticks blur together, one short tick at the opening remains. You feel it only on a trackpad with a finger resting on it. Accounts differ on whether macOS plays haptics for an app that is not in front, so the first spike tests that too.

An activity is temporary: a build, an agent thread, a keep-awake session. A module is a small widget that stays. Neither widens the closed island. Even volume and brightness notices appear only inside the open panel. Displays without a notch show a small unlabeled handle during activity. The accessibility hint summarizes up to two items, prioritizing requests over progress and progress over ambient information.

The expanded island (`620 pt` solid pure-black panel, plus a clean top bar with `Awake · <remaining>` and a subtle settings gear icon) renders a **unified 2-column / full-width tile grid** driven by `island.modules` (default `["ai-usage/limits", "servers", "shelf"]`). Built-in tiles (`"servers"` at `"half"` width, `"shelf"` at `"full"` width) and extension tiles (`"ai-usage/limits"`, `"amp/threads"`, or any `"<ext>/<widget>"` with `"island"` in `surfaces` and `island_size = "half" | "full"`) flow through the same row packer: adjacent `"half"` tiles pair side by side (50% / 50%) and `"full"` tiles span the full width (100%). Extension tiles stay warm in the island `AppView` cache across notch expand/collapse and receive the forced-dark blackout theme automatically.

| Surface / Tile | Shows | Comes from | Milestone |
| --- | --- | --- | --- |
| Top bar (right) | Keep-awake countdown (`Awake · 1h 42m`) and subtle settings gear | kernel | M4 |
| Row 1, Left (`half`, default) | **AI Limits Remaining** (`ai-usage/limits`): stacked Codex and Antigravity dials with reset countdowns. The right column shows weekly quota and reset day when available. | bundled `ai-usage` extension (enabled by default) | M3 |
| Row 1, Right (`half`, default) | **Servers** (`servers`): compact scrollable list of running dev servers and watched processes with port numbers | kernel | M3 |
| Row 2, Full width (`full`, default) | **File Shelf** (`shelf`): horizontally scrollable file chips (drag any single file out to remove it from the stack) plus a dedicated **`Drag All (N)`** stack handle. Dragging files over the closed notch shows an expanding black/amber drop halo (`Drop N files to shelf`) | kernel + native drag source | M4 |
| Optional extension tiles | Any installed extension widget added to `island.modules` (for example, `amp/threads` from the bundled `amp` extension) | `@bip/api` extensions | M3 |
| Transient HUD (inside island) | Volume & brightness sliders in place of macOS's own HUD, and short clipboard copy / script progress / agent activity notices | kernel / `bip island push` / `bip.island.push` | M3, M4 |

Now Playing, Amp threads, and Favorite Apps are omitted from the default `island.modules` to keep the expanded island uncluttered; `amp` is one-click installable from **Manage Extensions** and its `amp/threads` tile can be added to `island.modules` whenever desired. A finished transient activity stays for `island.finished_for` (5 seconds by default). Built-in strips (`show_awake`, `show_servers`, `show_shelf`, `show_media_hud`) each have a switch under `[island]`.

The bundled `amp` extension runs entirely through `@bip/api` (`bip.exec`, `bip.secrets`, `bip.settings`, `bip.island.push`/`end`). Its background poller reads `amp top --stream-jsonl` (where each thread carries optional `id`, `title`, `url`, `project`, `status`, `updatedAt`, `working`, and `executorConnected` fields) and, when the user sets an `api_token` secret in **Manage Extensions → Settings**, checks Amp's external API for `awaiting_approval`. Transitions post transient island activities with optional `sound` cues (`"done"` / `"attention"`) governed by the extension's `sounds` setting.

The bundled `ai-usage` extension runs entirely through `@bip/api`. Its background task queries Codex (`codex app-server` `account/rateLimits/read`), Antigravity ([`agy usage --json`](https://antigravity.google/docs/cli/commands/usage)), and optionally Claude (when `claude_api_key` is set in **Manage Extensions → Settings**). The full AI Usage view includes Claude and all reported limits.

The launcher and Island share a dial with 50 marks, each worth two percentage points of remaining quota. Low quota turns amber at the configured threshold. Stale readings stay muted and missing readings never appear as zero. Hover inverts the dial center and brightens the countdown without filling the row or drawing a center divider. An arrow appears beside the provider where space allows.

Dev servers are the programs of yours that listen on a port. The kernel asks macOS for them while the list is on screen, so it costs nothing the rest of the time. `lsof` took 35 ms for this on your Mac. Programs that live inside an app bundle or a system folder are left out. In that test this kept three rows, among them a Node server on port 3000 and Bun on 5392, and hid five. A click opens the address in the browser. In both the Island and the Servers lens, the Stop icon names the process on hover and asks before stopping it. A program without a port, such as opencode, appears once you add its name to `processes`.

The shelf holds references to the files you drop on the notch, not copies, and keeps them until you remove them. NSH gives a view the files dropped on it. I found no way in NSH to start a drag back out to another app, so that half lives in a native component in `ext/bip-native` (`<FileDragSource>`), while right-clicking a file in the shelf also offers copy, reveal in Finder, and remove actions.

To show volume and brightness itself, bip takes those keys with an event tap and makes the change, because otherwise macOS draws its own display as well. Without Accessibility, bip leaves the keys and the display to macOS.

Bip checks for Vorssaint and competing filters before taking a key. If one appears later, the island's next one-second visibility check releases the tap and tells Settings why the keys are paused. The switch stays on. **Check Again** retries without changing the saved preference.

On macOS 27.3.1 the signed prototype handled nine synthetic system key presses. Independent readings confirmed steps of 1/16 for volume and brightness, 1/64 with ⇧⌥, and mute. A downstream observer saw both press and release without Bip's tap and neither with it. This run did not test the physical keyboard or record the system's own display.

Extensions contribute island tiles through `[[widget]]` with `"island"` in `surfaces` and `island_size = "half" | "full"`, and can also post transient activities with a `when` bundle filter so context-specific status leads while that app is in front:

```toml
[[widget]]
id = "threads"
title = "Amp Threads"
entry = "src/Widget.tsx"
surfaces = ["launcher", "island"]
launcher_span = 6
island_size = "half"
```

Opening works as on an iPhone: the black shape grows smoothly into the `620 pt` black island. Every tile, server, or shelf item is directly interactive, and a click on the black padding around them does nothing.

Scripts and agents post to the island without writing an extension: `bip island push --id build --title "Building" --progress 0.4`, then `bip island end --id build --title "Build passed"`. `--when com.superlogical.rex` puts such an activity first while Rex is in front. `[island].modules` orders the built-in and extension tiles, and `[island].enabled` switches the island on or off.

## Styling: Bip V5 visual system, on Nex's code structure

Bip uses **V5 Clean Pass** across the palette, calculator, actions, clipboard, mixer, files, island, switcher, cleaning mode and settings. Tinycast, Vorssaint and Raycast informed window behavior and ergonomics in [their reference notes](reference/). Bip keeps content on a solid surface in both appearances.

- **Geometry & materials:** The `748×476` palette (`22 pt` radius) uses `surface-opaque` with no window backdrop, even when focused. Settings (`920×600`, `18 pt` radius), onboarding, editors and confirmation dialogs are opaque too. Dynamic Island (`620 pt` expanded, `28 pt` bottom corners) and Cleaning Mode blackout are solid black. The floating App Switcher retains its glass tray.
- **Typography:** `Geist` (or system UI sans fallback) for interface copy; `Geist Mono` with tabular numerals for math, file sizes, percentages, ports, and paths.
- **Color restraint:** Monochrome surfaces with **zero decorative status/indicator dots**. Warm amber (`#F59E0B` dark / `#D97706` light) is reserved exclusively for active Keep Awake sessions, `>100%` audio boost, drop targets, active selection rims, and low remaining AI quota. Red (`#EF4444` dark / `#DC2626` light) is reserved exclusively for destructive actions and errors.
- **Chrome minimalism:** Palette views have no bottom footer bars (a single `?` button opens the shortcuts overlay). `⌘K` menus show icons for common actions and red trash for destructive actions, without inline shortcut clutter. Settings replaces inline `config.toml` / `hosts/*.toml` text pills with subtle `⚙` gear icons whose hover tooltip names the exact TOML file path (`Can be configured in ~/.config/bip/…`).

What bip takes from Nex is how styling code is organized. Nex is MIT, so bip can adapt its code with a notice, and its conventions transfer directly because bip uses the same framework.

| Rule in bip | How Nex does it |
| --- | --- |
| Colors are tokens in `theme.json`, with one dark and one light set. No raw hex in views and no `dark:` variants. | 144 tokens per scheme; "never raw hex in presentation code" |
| Sizes, radii, type and motion live in `src/ui/tokens.ts`. | the same file |
| Every styled control is a wrapper in `src/ui` over an unstyled `nsh/base` component. Features import only from `src/ui`. | one folder, one barrel file |
| Platform differences live in `paletteWindowLevel()`, `frosted()` and `islandGlass()`. Views never branch on the OS. | `src/ui/glass.ts` |
| Floating controls have an opaque fallback. The main surface stays solid as focus changes. | the same |
| In-app shortcuts come from one commands table with `mac`, `windows` and `other` keys: ⌘ on macOS, Ctrl elsewhere. | `src/state/commands.ts` |
| Every interactive element has a `testID` and an accessibility label. | tests select by them |

Following [NSH’s material guidance](https://github.com/longbridge/nsh/pull/9376), Bip avoids compositing glass across the whole palette on every frame. Only floating controls such as `⌘K`, dropdown menus, shortcut help, tooltips, toasts and HUD pills use regular Liquid Glass on macOS 26+. They use a transparent fill, `surface` as the glass tint, a hairline rim and a soft shadow. Windows and Reduce Transparency use an opaque `popover` fill and a visible border. The switcher also respects Reduce Transparency.

The expanded Island keeps its black panel and solid tiles. The activity, Awake and settings controls, `Drag All` handle and temporary HUD use clear Liquid Glass with a dark tint so the text stays readable in Light Mode. Reduce Transparency switches these controls to opaque `island-control` without changing their size.

Bip is light or dark as the system is, and changes with it. Your `theme.toml` overrides tokens. NSH's `setTheme` replaces the whole theme, so bip merges your overrides over a copy of the built-in one and applies the result on reload. Extensions get the same controls through `ui` in `@bip/api`, and the API's runtime applies the same merged theme inside each extension engine, so a card you write matches the shell.

The V5 visual language is locked in `theme.json`, `src/ui/tokens.ts`, and `src/ui/`. The palette keeps a fixed `748×476` size; drag the top bar padding to move it until the next time it opens. Bip Settings is an ordinary `920×600` window so System Settings can come to the front; drag its header or empty sidebar space to move it, and it remembers its position when reopened.

Typing replaces cards with rows immediately, and arrow keys move selection without waiting on animation. The palette, Settings and onboarding use NSH's `smoothWheel` for mouse-wheel notches. Trackpads keep native scrolling and Reduce Motion turns off the glide. Hover and selection change the background of a control in place. Files and history keep their list and preview side by side. Only the island grows and contracts; Reduce Motion skips that transition.

None of the rules above reach Linux, because QML has no `src/ui` and Nex's code does not apply there. The token names and values do. The daemon serves the merged theme as state over the socket, and one `Theme` object in bip's QML exposes it, so the Linux surfaces and your extension QML read the same tokens and follow `theme.toml`. The controls themselves are written again in QML.

## Menu bar icon, updates and sounds stay out of the way

The menu bar icon appears only while something is on: a keep-awake session, or an app whose volume you changed. Because keep awake starts with the charger, you will see it whenever the Mac is charging. Its menu has Settings, Restart to Update when an update is ready, and Quit. There is no panel behind it. The palette has the same three as rows, for when the icon is hidden.

Bip checks the signed GitHub Releases feed (`https://github.com/frixaco/bip/releases/latest/download/latest.json`) when due at startup and while running. The default interval is five minutes. Explicit `[updates].check_interval_hours` values of 1–168 override it, and `feed_url` selects a custom source. The shell checks the kernel's persisted deadline once a minute and retries deferred automatic installs. `[updates].mode` defaults to `ask` and can be set to `install`, `ask`, or `off`. `nsh/updater` owns Ed25519 manifest/package/delta verification and downloads, while the kernel (`crates/bip-core/src/updater.rs`, owned directly by `Kernel`) persists check cadence (`update-meta.json`), tracks `UpdateState`, gates unattended restarts behind `QuietMomentPolicy` (palette hidden, cleaning mode off, and zero active scripts), and persists Keep Awake and Volume Mixer resume state in a one-shot `RestartState` snapshot (`update-restart.json`) consumed on the next launch. Both transports expose `updates.status`, `updates.check`, and `updates.restart`.

NSH's updater (`nsh/updater`, configured in `nsh.json` under `"updater"` for GitHub Releases `frixaco/bip` with `publicKey`, `source: "runtime"`, `allowHttp: true`, and trusted `packages.roots`) supports two layers of patched updates, coordinated by `src/state/updates.ts`. Bip checks for a signed OTA `.nshpkg` code patch first (`checkForPackage` → `downloadPackage` → `restartToPackage`), which updates TSX/JS code without replacing the signed app shell or invalidating macOS privacy grants. When no newer package applies or the native shell/runtime changed, Bip falls back to a zstd delta-patched whole-app update (`checkForUpdate` → `downloadUpdate` → `installAndRestart`, because `installOnQuit` waits for a quit that can be weeks away). Before either restart, the UI calls `updates.restart` to persist Keep Awake and adjusted Volume Mixer entries in `update-restart.json`; on the next launch `Kernel::open` consumes that snapshot and restores both states (ignoring apps that are no longer running). `scripts/release-patch` builds signed `.nshpkg` patches, `latest.json` + `latest.json.sig`, and zstd delta patches via `scripts/nsh publish` and `scripts/nsh update-manifest`. For local UI iteration against an installed `Bip.app`, pointing `[updates].feed_url` at `http://127.0.0.1:4199/latest.json` and running `scripts/local-patch` publishes a signed local `.nshpkg` + zstd delta patch and nudges the running app (which also checks loopback feeds automatically on palette reveal).

Both update paths wait for queued settings writes, including shortcut changes, before requesting a restart. They leave the user's configuration files in place. NSH restarts skip `quitRequest`, so Bip closes the lid guard on the actual `quit` event. An installation that fails before quitting leaves the session running. On launch, `power.json` takes precedence over the restart snapshot, which can only seed a missing manual session. A real crash still withholds closed-lid mode until the user re-enables it.

Bip plays subtle audio cues (`"done"` or `"attention"`) only when an extension or island activity passes `sound` to `bip.island.push` / `bip.island.end` (for example, the optional bundled Amp extension's `sounds` toggle in **Manage Extensions → Settings**).

## Permissions are requested when a feature is first used

A feature that is switched off runs nothing: no watcher, no event tap, no registered key. Bip asks for a permission the first time a feature needs it and never at launch, and each feature has a defined behavior without it. Some features start on their own, and for those the first use is the first time you use them by hand. Clipboard capture begins once you have opened clipboard history and allowed it. An automatic keep-awake session runs without closed-lid mode until you have answered its administrator prompt. A crash never asks for anything.

| macOS permission | Features | Without it |
| --- | --- | --- |
| none | palette, catalog, hotkeys, calculator, script commands, keep-awake sessions, configuration | |
| Accessibility, for the entire Mac | pasting from clipboard history, volume and brightness in the island, cleaning mode, pointer movement, app switcher | the entry stays on the clipboard; macOS shows volume and brightness itself; the other three refuse to start |
| Pasteboard access, set to always allow | clipboard history | macOS asks before bip reads a copy |
| Screen Recording | window pictures in ⌘Tab | icons and titles |
| System Audio Recording | per-app volume | master volume and device picker only |
| Full Disk Access | file search in protected folders | those folders are missing from results |
| Automation | restart, shut down, log out, empty trash, toggle appearance | the action reports that it failed |
| Administrator, once | closed-lid mode | the toggle stays off |
| Notifications | session ended, battery cutoff, heat cutoff, bip staying down after five crashes | silent |

On macOS 27.3.1 the packaged prototype's first Home scan prompted separately for Downloads and iCloud Drive. The first file query waited for those decisions. Subsequent queries used the saved index.

On the same Mac, requesting Accessibility with `AXIsProcessTrustedWithOptions` from the signed prototype showed no prompt. Bip links directly to **System & App Protection Override**. The Developer ID build in `out/` was absent from Recently Requested. After copying it to `~/Applications`, searching for Bip Prototype in the **+** picker reached the choice between **Override System Protections** and **Choose Apps**. Only the former grants control of the whole Mac.

**Open Settings** requests access from Bip itself before opening the pane. **Show Bip in Finder** reveals the running bundle. For two minutes after the request, Bip checks for full access while the requesting page stays open. On approval it brings that window back only if System Settings is still in front. Returning to the page also checks access without prompting.

An ad hoc rebuild with the same path and bundle ID lost the full Accessibility grant. A Developer ID rebuild kept it: the code hash changed, the designated requirement stayed the same and the new app opened from `~/Applications` passed the full-access check without another approval. It then detected Vorssaint and left the volume and brightness keys alone. **Check Again** in Dynamic Island settings repeats the check without changing the switch.

macOS 27.3 changed the Accessibility permission. For an app that is not an assistive tool, System Settings now calls it System & App Protection Override and lets you grant either the entire Mac or only the apps you choose. This document keeps the short name. The old check, `AXIsProcessTrusted`, reportedly says yes as soon as one app is chosen, so bip asks about all applications, with an option that 27.3 added. Developers also report that with chosen apps only, an event tap can be created and then receive nothing, and a synthetic ⌘V reaches only those apps. Cleaning mode, pointer movement and the switcher therefore refuse to start without the full grant and say which choice to make. A paste into an app you did not choose stays on the clipboard. Full Disk Access can be limited to chosen folders in the same way, and file search then misses the others.

macOS checks a program that bip starts against bip's permissions, not against its own. Bip therefore starts script commands, and everything an extension runs through `exec` or `spawn`, with `responsibility_spawnattrs_setdisclaim`, a private call that makes the new program answer for itself. Such a program does not get bip's Full Disk Access or Accessibility: a script that needs one asks in its own name or fails. A script header or an `[access]` table can opt back in with `inherit_permissions`, after one question from bip. That question protects you from a script you did not write, not from a program that already runs as you and could edit bip's files. If a macOS update removes the call, programs run with bip's permissions, which is what macOS does by default, and bip says so. An extension's `fs` calls run inside bip and do have its permissions, within the folders its table lists.

Secure Input is not a permission, but it acts like a missing one. A password field, a password manager or a terminal with secure keyboard entry turns it on, and Tinycast's documentation says it "hides every key press from apps like Tinycast". While it lasts, cleaning mode refuses to start, the switcher hands ⌘Tab back to macOS, and a paste from history stays on the clipboard. Bip's global hotkeys are registered with Carbon and are not a tap, so they should keep working, as Tinycast's documentation says its own do; M1 confirms that in a password field.

macOS ties these grants to the app's code signature, so bip uses your Developer ID from the first build you use daily, as [decision 6](#decisions-you-made) says. Development builds use a separate bundle id, so they never share grants or data with the installed app. NSH's packager signs with `--sign`; notarization is a manual step with Apple's tools. Windows has no such prompts, and its limit is that bip cannot send input to elevated windows. On Linux the desktop portal asks before it grants a global shortcut.

## Building bip needs Rust and the nsh tool, not Chromium

Bip never builds or ships a browser engine. NSH draws with each platform's own toolkit, AppKit on macOS and Win32 with Direct2D on Windows, and runs TSX in QuickJS, a small JavaScript engine compiled into the app. A `<WebView>` element is the system's WKWebView or WebView2, and only an extension that uses one loads it. On Linux, Quickshell and Qt 6 come from the distro's packages, so bip builds neither.

| | macOS | Windows | Linux |
| --- | --- | --- | --- |
| To build | Xcode Command Line Tools, rustup, Zig (`mise.toml`), `nsh` | Visual Studio Build Tools (C++ workload, Windows 11 SDK), LLVM, rustup, Zig (`mise.toml`), `nsh` | rustup, Zig (`mise.toml`), and a C compiler |
| To run | nothing extra | nothing extra | the `quickshell` package |

One `nsh` binary runs, checks, tests and packages the app. It installs with `brew install longbridge/tap/nsh` or NSH's install script. An app that is only TSX needs no Rust toolchain; bip has Rust crates, so it needs Cargo, and `fff-search` compiles its own copies of libgit2 and LMDB, which is what the C compiler is for.

The kernel exports a typed `capabilities` object in `Kernel::settings()` (covering `os`, `configDisplayDir`, `fileManagerName`, `trashName`, `settingsAppName`, `modifierStyle`, `audioMaxVolume`, and feature flags such as `supportsSwitcher`, `supportsIsland`, `supportsPermissionsPane`, `supportsQuickLook`, `supportsHaptics`, `supportsLidSetup`, and `supportsThermalGuard`). Shared TSX views read these capabilities instead of branching on the OS, so Windows automatically uses `Explorer` / `Recycle Bin` labels, `Ctrl`/`Alt`/`Win` key hints, `0–100%` mixer sliders, and `%APPDATA%\bip` config tooltips while hiding macOS-only App Switcher, Dynamic Island, and TCC permission panes.

Platform-specific implementations in `crates/bip-platform` are strictly `#[cfg(target_os = "macos")]` / `#[cfg(target_os = "windows")]` gated behind `Native`, `LocalSocket` exposes an OS-agnostic `LocalStream` (Unix domain sockets on macOS, named pipes on Windows), and `bip-core` resolves `os/<macos|windows|linux>.toml` automatically with Windows drive-path support in `[files].roots`.

```sh
./scripts/nsh run                    # macOS: develop with isolated dev profile
./scripts/nsh.ps1 run                # Windows: develop with isolated dev profile (pinned NSH SDK)
./scripts/nsh check                  # NSH's checks
./scripts/nsh test                   # UI tests against the real app, headless
cargo test --workspace --locked      # kernel & platform tests, no window
./scripts/package out                # macOS: nsh package, helper + LaunchAgent + codesign
```

During development a TSX change reaches the screen in about 120 ms without a restart, by NSH's own number, and a Rust change rebuilds and restarts the app. On Linux, Quickshell reloads QML on save and only a daemon change needs a rebuild.

`scripts/package out` stages `Bip.app`, adds the command-line helper (which also acts as the lid guard) and the opt-in launch agent, then signs and verifies the app. It uses the local signing identity in `BIP_SIGN_IDENTITY` for both the helper and the app, or ad hoc signatures by default. Local builds skip timestamping and notarization. Packaging adds two files that NSH cannot package directly:

1. Run `nsh package --target macos --sign "<identity>"`.
2. Copy the `bip` command, which is also the lid guard, to `Contents/Helpers/bip`, and the launchd agent's plist to `Contents/Library/LaunchAgents/`. The command cannot go in `Contents/MacOS`, because Mac disks ignore case by default and `bip` would be the same file as the app's own `Bip`.
3. Sign `bip` with Hardened Runtime, then sign the app again and keep its entitlements and flags.
4. Check the result with `codesign --verify --deep --strict`, and only then make the release archive, because NSH's updater refuses an app with a broken signature.

The app also has to declare what it asks macOS for. `NSAppleEventsUsageDescription` and `NSAudioCaptureUsageDescription` go in `macos.infoPlist` in `nsh.json`; they are the texts of the Automation and System Audio Recording prompts. `com.apple.security.automation.apple-events` goes in `macos.entitlements`. A signed app runs with Hardened Runtime, which refuses every Apple event without that entitlement and shows no prompt. On Windows, `scripts/package.ps1` performs the same copy step for `bin\bip.exe`, bundled `Extensions\`, `ExtensionSDK\`, and `LICENSE`, then wraps the staged directory with Inno Setup 6 (`packaging/windows/bip.iss`) into a per-user `Bip-<version>-windows-<arch>-setup.exe` installer (Start Menu shortcut, `bip://` URL scheme, `App Paths`, `REG_EXPAND_SZ` `PATH`, Start at Login, optional Authenticode signing) alongside the portable `.zip` update archive.

Run checks locally. The release Mac's optional Git `reference-transaction` hook queues `scripts/push-release` after pushes to `origin/main`. A local lock serializes exports of the exact pushed commits. The publisher checks GitHub's main tip before building, before uploading a draft and before making it public. The first release establishes the native baseline. Later pushes compare against the last published tag, so a failed native build cannot be skipped by a later UI change. Documentation and tests alone need no release.

Native changes raise the staged app and `bip-native` versions together. The Mac builds its signed archive and cross-compiles the Windows x64 runner and CLI with `cargo-xwin`. UI changes reuse the cached native archives. Each release includes those archives for devices that missed a native update, a signed package requiring that native version, and the signed manifest. NSH generates deltas against the previous cached release when useful. Notarization, Windows executable icon embedding, Authenticode and the Windows installer remain separate steps.

On Windows MSVC, `fff-search` uses its `ripgrep` glob matcher because its `zlob` feature explicitly links the dynamic Microsoft runtime, which conflicts with NSH's static runtime. Bip still calls `zlob` directly to walk directories and apply exclusions on both platforms.

NSH reports 17.6 MB for a hello-world TSX executable on macOS. The first arm64 prototype executable with the kernel, `fff-search` and SQLite measured 26.8 MB. Packaging took 4 min 17 s on the development Mac while the AppKit test host was also building. This is one local run, not a clean-build benchmark.

## Plan: six spikes, then six milestones

The spikes come first because each can change the design. Each is a throwaway program, a few days at most.

- [ ] 1. A hotkey palette with one hot-reloaded extension card, built in NSH on macOS. This tests an `AppView` inside a window, and measures the memory of one engine per surface with the card on two surfaces at once. It runs one engine with no window, as a background task needs. It also checks the basics the design assumes: an accessory app with no Dock icon, the palette over a full-screen app and the island gone there, clicks through the island's empty area to the menu bar, hover and trackpad ticks on a panel that does not activate, a launchd agent that starts the app and brings it back after a crash and after a panic on the engine thread, a script that runs without the app's permissions, and whether a rebuild signed with your Developer ID keeps its Accessibility grant.
- [x] 2. Settled (`M3-06`): packaged builds keep whole-extension reload on save rather than shipping NSH's `dev` hot-patch feature, for smaller binary size and cleaner isolation.
- [ ] 3. `fff-search` on your home folder: index time, memory and 95th-percentile query time, in the main process and in a child.
- [ ] 4. Taking over ⌘Tab and capturing a window thumbnail on your macOS, with and without the private calls, and with Secure Input on. It also kills the program while it holds ⌘Tab, to check that macOS's own ⌘Tab works again at once, without a relaunch.
- [ ] 5. One Core Audio process tap: gain, boost to 200%, and the delay it adds on built-in speakers and on Bluetooth. It also sends a pause to the app that is playing, to see whether macOS accepts it.
- [ ] 6. A Quickshell palette in an Omarchy 4.6 VM that searches a stub daemon over the socket on every keystroke. This measures the delay per keystroke and the memory of a second Quickshell process. The delay decides whether the Rust client plugin is built. It tests whether focus returns to the previous window when the palette closes, whether QML outside Quickshell's own folder reloads on save, and whether a key bound through bip's Lua file reaches a `GlobalShortcut` registered beside Omarchy's.

The design is locked in this sense. The split into kernel and front end, the one kernel API with its two transports, the configuration layout, the extension manifest and the feature list for M1 to M4 are fixed. Each spike can still change one thing, and its fallback is already chosen:

| Spike | If it fails |
| --- | --- |
| 1 | Extension surfaces become child windows that bip positions. If you find the memory of one engine per surface too high, a widget can be placed on one surface at a time. Without trackpad ticks the island opens silently, and without hover it opens on a click. If NSH cannot draw the palette or the island at all, the front end is replaced and the kernel stays. |
| 2 | Settled (`M3-06`): packaged builds keep whole-extension reload on save without NSH's `dev` feature. |
| 3 | Bip builds a compact name index of its own behind the same trait. |
| 4 | If neither the tap nor the private call takes ⌘Tab, the switcher moves to a key of its own and ⌘Tab stays macOS's. If no capture works, pictures fall back to icons and titles. |
| 5 | Per-app sliders are left out on outputs where you find the delay too long, and the master slider and device picker remain. If the pause is refused, bip only mutes the speakers. |
| 6 | The Rust client plugin is built. |

The Windows and Linux sections are designs from reading, with less source behind them than the macOS ones. Each gets its own review when its milestone starts.

| Milestone | Contents | Done when |
| --- | --- | --- |
| M1 | palette with ⌘K, app search and ranking, hotkeys, script commands, clipboard history, configuration, `bip` command, launchd agent | bip answers ⌘Space, ⌥1 and ⌥2 every day, within the budgets in the search section. Tinycast is quit while bip runs, because both bind the same keys, so its file search and calculator are missing until M2 unless you start it again. |
| M2 | file search, calculator and conversions, System Settings panes, system actions, favorites, aliases, quicklinks, site shortcuts, web search, emoji, `bip://` links, automatic updates | Tinycast is uninstalled. Its widgets and AI usage come back in M3. |
| M3 | extension host and API, hot reload, cards, island, dev servers, AI Usage and Amp extensions, sounds | you edit a card's TSX and it changes on screen; the island shows a finished Amp thread. Vorssaint's own island is switched off from here, so two do not share the notch. |
| M4 | keep awake, menu bar icon, cleaning mode, mixer, pause when headphones disconnect, app switcher; then now playing, the file shelf, and volume and brightness in the island | Vorssaint and FinderTab are quit for good |
| M5 | Windows port, starting with a throwaway palette that tests focus return, Acrylic and `RegisterHotKey`; a restart after a crash | M1 to M4 features pass on Windows 11, without the macOS-only App Switcher or Dynamic Island |
| M6 | Linux: the daemon and the Quickshell front end | the palette, island and cleaning mode work on Omarchy and on plain Hyprland first, then on KDE, Sway, niri and COSMIC, with the gaps listed above |

The kernel is tested without a window, with `cargo test` against fake platform backends, which is why it has no NSH dependency. The UI is tested with `nsh test`, which opens the real app headlessly, emulates each platform and seeds storage; Nex runs the same setup on macOS, Linux and Windows in CI. The socket protocol is tested with `cargo test` against a daemon with fake backends. Permissions, hotkeys, audio and the lid cannot be tested headlessly, and the Linux QML has no automated test in this design, so each feature section above becomes a manual checklist on a real machine.

Releases on macOS and Windows use `scripts/package`, `scripts/release-patch`, and NSH's updater with signed `.nshpkg` OTA patches, zstd delta patches, and a signed `latest.json` manifest on GitHub Releases (`frixaco/bip`), which is public so the updater needs no token. On Linux a release is the `bip` binary and the QML folder in one archive or distro package that depends on `quickshell`, and the system's package manager updates it.

## What is not verified

The packaged Mac prototype opened Calculator, hid and reopened with ⌃⌥Space and restored an unfinished query. These checks did not exercise Secure Input, privacy grants or a login agent. Beyond the six spikes, the following questions remain:

- Quickshell was read about in its 0.3.2 documentation, not run, and I did not read its source. Which compositors honor its blur, and whether the GlobalShortcuts portal accepts a daemon with no window, are unknown.
- Omarchy was read at tag `v4.6.1`, not installed, and I did not check which Hyprland and Quickshell versions it ships. Unknown there: whether a second Quickshell process runs cleanly beside `omarchy-shell`, whether `GlobalShortcut`s can be added and removed while Quickshell runs, whether Hyprland reloads when a Lua file its config loads changes, and whether Omarchy's lid script and bip's lid lock get in each other's way.
- The Rust client plugin rests on cxx-qt's book and Caelestia's README. I built no plugin and loaded none into Quickshell. Unknown: whether a plugin's objects survive Quickshell's reload on save, how a plugin holds up across Qt and Quickshell updates, and what Quickshell's LGPL asks of a plugin loaded into its process.
- Open macOS questions: which pasteboard read triggers the system's alert, whether Carbon hotkeys fire under Secure Input, whether other grants survive a rebuild, whether grants survive Developer ID certificate renewal, and whether bip's launchd agent starts an NSH app and restarts it cleanly after a crash.
- That macOS counts a program bip starts as bip comes from an Apple engineer's answer on the developer forum. That the private call undoes this comes from Chromium's use of it. I tested neither.
- How macOS 27.3 treats an app with a partial Accessibility grant comes from Apple's release notes and support page, reports by two developers, and Tinycast's source. I tested none of it.
- The tap limits in the mixer section come from FineTune's issue tracker and two developers' write-ups, not from a tap of my own.
- The Mac prototype fetched 204 USD quotes including 39 crypto rates, and the mirrored BTC quote matched. The providers' terms, limits and uptime remain unchecked.
- A headless NSH engine in the Linux daemon is an idea from a dependency list, not a test. That Omarchy serves the PulseAudio protocol is inferred from `pamixer` in its package list.
- Local Developer ID packaging (with helper, launch agent, and local Ed25519-signed `.nshpkg` / zstd delta staging via `scripts/local-patch`) has been verified on this Mac; Apple notarization (`spctl -a -vv`, `stapler validate`) and end-to-end GitHub Releases delivery remain untested.
- That the island passes clicks through its empty area and gets hover without activating comes from NSH's documentation and source, not from a run.
- Trackpad ticks from an app that is not in front. Two projects report opposite results, and I tried nothing.
- Pausing the app that plays. Reading what plays worked once on this Mac; I sent no pause.
- Whether the brightness fallback works with an external display (the closed-lid test used only the built-in display). On AC with no external monitor and `display_may_sleep = true`, macOS's idle display timer slept the panel while Bip held `PreventUserIdleSystemSleep` and `SleepDisabled = 1` with zero system sleeps.
- Dragging a file out of the shelf, for which NSH has no call that I found.
- The keyboard-layout test used a Russian key table I wrote by hand, not the layouts macOS reports.
- The list of dev servers comes from one `lsof` run on this Mac.
- Whether bip's launchd agent keeps working after an update replaces the app and restarts it.
- The links that open a new Claude or ChatGPT chat were read about, not opened.
- How bip learns that another app holds a key on macOS. Apple's header says in one place that an exclusive registration fails when any other app has the key, and in another only when that app's registration is exclusive too.
- Whether cleaning mode blocks the power button and Touch ID.
- Whether macOS's heat reading reaches "serious" soon enough in a closed bag. I read it once, on a cool Mac.
- How large bip's own calculator engine grows. Tinycast's is 9,500 lines, and I did not read fend's unit definitions to see what can be adapted.
- The panic hook that tells the kernel the shell's engine has died is a design on paper. That a module function runs on the engine thread comes from NSH's documentation.
- Whether changing the lid action (`powercfg /setacvalueindex ... SUB_BUTTONS LIDACTION`) on a Windows laptop needs administrator rights (desktop Windows 11 PCs without a lid switch cleanly report `lid_ready = false` via `powercfg /query`).
- End-to-end Windows GitHub Releases OTA update delivery and laptop closed-lid hardware testing remain untested; live Windows 11 desktop runs verified `748×476` palette rendering, frameless embedded `AppView` extension cards, `Alt+Space` `RegisterHotKey` toggle + focus return, WASAPI mixer, `GetExtendedTcpTable` dev servers, Named Pipe `bip.exe` CLI, and `scripts/package.ps1`.
- Whether a logind lid lock is enough on GNOME and KDE, which hold their own.
- Amp's external API was read about, not called. The local thread stream was tested on this Mac.

## Decisions you made

You settled the first five on 2026-12-20, the next two on 2026-12-22 and the last on 2026-12-23. On 2026-12-22 you also settled two smaller points: after a crash with the lid closed the Mac sleeps instead of resuming the session, and file search moves up to M2.

1. **License.** Tinycast is AGPL-3.0 and Vorssaint is GPL-3.0-or-later, so translating their Swift into Rust makes bip a derivative work. MIT keeps bip free of that and matches Nex, fff and fend, but every feature is written from described behavior, and the calculator's phrase grammar and data tables are rebuilt. AGPL-3.0 would have allowed close ports of both. Bip is MIT. The rule that follows: bip's code is written from this document, the [reference notes](reference/) and public API documentation, with neither project's Swift open beside it, and none of their data tables are copied. The reference notes describe behavior in their own words and hold none of either project's code.
2. **Linux desktop.** You chose Quickshell for Linux, which needs a Wayland compositor with layer-shell: KDE, Hyprland, Sway, niri or COSMIC. Bip will not run on GNOME. You run Hyprland and want Omarchy supported, so M6 targets both first. Hyprland is also the only compositor where Quickshell has its own global shortcuts.
3. **Private macOS calls.** Locking the screen, toggling Bluetooth, taking over ⌘Tab, thumbnails of minimized windows, now playing, brightness and starting programs without bip's permissions all use calls Apple does not document. Tinycast, Vorssaint and the open-source notch apps use them, and Chromium uses the last one. Allowing them rules out the Mac App Store and means a macOS update can break one. Bip uses them, each looked up at run time with the feature degrading when the call is missing.
4. **Oldest macOS.** You run macOS 27. Supporting only 26 and later removes the pre-glass fallback and several older code paths; NSH itself goes back to 14, and the mixer needs 14.4. Bip supports 26 and later.
5. **AI providers.** Bip starts with Codex and Antigravity limits through their local tools, plus Amp threads.
6. **Signing identity.** macOS ties every permission grant to the app's signature. You are in Apple's paid developer program, so bip is signed with your Developer ID and can be notarized for other people. The certificate on this Mac expires on 2027-02-01, so a new one is needed before bip is signed after that date.
7. **Defaults.** You answered 44 questions about how bip behaves, and the feature sections hold the answers as bip's defaults. Where you had no preference about a key, bip follows Raycast, then Tinycast, then Vorssaint. You turned down four things: finding images by the words in them, the next meeting in the island, a menu bar panel with tabs like Vorssaint's, and other suggestions when nothing matches. You then settled two points about the lid: its switch applies to every keep-awake session, and the built-in display turns off while the lid is closed.
8. **Island, switcher and limits.** Opening the island works like the one on an iPhone: it grows into a bigger black island with content. The app switcher is for the Mac only. The spikes have no limits for now on an engine's memory, the file index's time and memory, or the delay of an audio tap, and you decide from what they measure.
9. **Visual system (V5 Clean Pass, 2026-12-25; materials revised 2026-12-31).** Option A keeps the `748×476` palette solid and reserves Liquid Glass for floating controls and the switcher. The rest of the approved layout stays: a 5-lens strip (`All`, `Clipboard`, `Mixer`, `Files`, `Servers`; no `Agents` tab), zero bottom footer bars (replaced by a single `?` button), zero decorative indicator dots, remaining-% circular rings for AI limits paired with an interactive Keep Awake card, generic Pinned items (no pinned hotkeys row), icon-driven `⌘K` menus without inline shortcut badges (red trash destructive actions at bottom), reversed 64/36 File Search split with a single `Quick Look` trigger, 2-row 3-tile solid-black Dynamic Island (AI Limits Remaining + scrollable Servers / full-width File Shelf with single-file drag-out + `Drag All` handle + notch drop halo; no player, Amp, or favorites tiles), zero-chrome `⌘Tab` App Switcher without `H`/`Q` shortcuts, ultra-minimal Cleaning Mode, and gear-icon hover tooltips for TOML config paths in Settings.
10. **Scope locks (`M2-02b`, `M2-27a`, `M3-06`, 2026-12-25).** `[files].roots` stays opt-in (`[]`) on first launch until the user picks folders or clicks **Add Home (`~`)** in Settings so macOS TCC prompts never ambush the user at launch. The macOS system actions table is locked at 12 actions (`lock`, `sleep`, `restart`, `shut-down`, `log-out`, `toggle-appearance`, `toggle-bluetooth`, `mute`, `hide-others`, `eject`, `empty-trash`, `quit-all`) for M2/M4. Packaged builds keep whole-extension reload on save rather than shipping NSH's `dev` hot-patch feature, prioritizing smaller binary size and cleaner isolation.
11. **Unified extension tiles & first-party migration (2026-12-25).** Main-window launcher cards and Dynamic Island tiles share one `[[widget]]` system (`surfaces`, `launcher_span`, `island_size`) and a unified `island.modules` list (`["ai-usage/limits", "servers", "shelf"]` by default) that mixes built-ins and extension tiles in the same 2-column / full-width grid. Both `ai-usage` (bundled and active by default via app-signature trust) and `amp` (bundled and one-click installable) live completely as first-party `@bip/api` extensions, retiring the hardcoded `launcher.usage`, `island.agents`, `island.show_ai_limits`, `island.widgets`, and `[sounds].agents` config keys. Extension hot reload uses an event-driven `notify` watcher with zero polling at rest, island extension `AppView`s stay warm across notch expand/collapse with forced-dark blackout theming, **Settings → Widgets** replaces legacy presets with direct pointer edge-drag resizing and drag-to-reorder on the 12-column grid, and **Settings → Extensions** (alongside the palette's **Manage Extensions** view) provides version, running/idle status, update, delete, enable/disable, verify/reload/logs, install, and inline `[[setting]]` controls.
12. **Dynamic Island is macOS-only (2026-12-27).** Like the `⌘Tab` App Switcher, the Dynamic Island notch/top-pill window, island media-key HUD, and island File Shelf stay macOS-only (`capabilities.supportsIsland = false` on Windows). Windows hides the Dynamic Island window and its Settings pane via capabilities while keeping the Palette's 5-lens strip (`All`, `Clipboard`, `Mixer`, `Files`, `Servers`), launcher widget cards, and live Dev Servers listing/controls.

## Sources

| Project | Revision read | License |
| --- | --- | --- |
| NSH, `longbridge/nsh` | pinned release `v0.12.0` (originally read at `f2297fe` / `v0.10.1`) | Apache-2.0 |
| Nex, `huacnlee/nex` | `e5e0b6b` | MIT |
| Quickshell, `quickshell-mirror/quickshell` | documentation for 0.3.2 only | LGPL-3.0 |
| Omarchy, `omacom/omarchy` | `9cf54d3`, tag `v4.6.1` | MIT |
| cxx-qt, `KDAB/cxx-qt` (option after spike 6) | book and README for 0.10.0 | MIT or Apache-2.0 |
| Caelestia shell, `caelestia-dots/shell` | README only, read 2026-12-21 | not checked |
| Hyprland wiki, `wiki.hypr.land` | binds, global shortcuts and IPC pages, read 2026-12-20 | n/a |
| Apple, `NSPasteboard.AccessBehavior` | developer documentation, read 2026-12-21 | n/a |
| Apple, macOS 27.3 release notes and support article 149699 | excerpts on System & App Protection Override, read 2026-12-22 | n/a |
| DGR Labs' blog and `makecindy/cindy` | excerpts on partial Accessibility grants, read 2026-12-22 | not checked |
| Apple Developer Forums, thread 756510 | excerpts on which app answers for a child process, read 2026-12-22 | n/a |
| Apple, `launchd.plist(5)` | manual page on macOS 27.3, read 2026-12-22 | n/a |
| Chromium, issue 40620172 | excerpts on `responsibility_spawnattrs_setdisclaim`, read 2026-12-22 | n/a |
| `fend-core` crate | `lib.rs` on docs.rs, read 2026-12-22 | MIT |
| `neo_frizbee` crate | 0.13.3, run on 112 app names 2026-12-22 | MIT |
| EdgeControl and textur | excerpts on trackpad haptics, read 2026-12-22 | not checked |
| `richardlinq/lidawake`, `ashahinL/macOS-Clamshell-Toggler`, `apoorvdarshan/macbook-24x7-agents` | README excerpts on the display behind a closed lid, read 2026-12-22 | not checked |
| FineTune, `ronitsingh10/FineTune` | issues 98 and 424 only | not checked |
| Frankfurter, `api.frankfurter.dev` | v2, called 2026-12-21 | not checked |
| currency-api, `fawazahmed0/exchange-api` | README only | not checked |
| `pulseaudio` crate | 0.3.2, crates.io entry only | MIT |
| Rune, `anomalyco/rune` (not used) | `2d290c88`, version 0.0.1 | MIT |
| fff, `dmtrKovalenko/fff` | `3a8d621e`, `fff-search` 0.12.1 | MIT |
| Tinycast, `abue-ammar/tinycast` | `b20ff2f`; 0.22.0 installed | AGPL-3.0 |
| Vorssaint, `vorssaint/vorssaint-utils` | `b30e70c`; 3.4.7 installed | GPL-3.0-or-later |
| Raycast (closed source) | version 2.18: manual, developer docs, changelog and blog, read 2026-12-22; pages listed in [the reference notes](reference/raycast.md) | proprietary |
| FinderTab, your local repo | `b18f2bc` | yours |

Crate versions were read from crates.io on 2026-12-19. The Amp CLI was the build of 2026-12-19 and the Codex CLI was 0.178.0. The per-OS mechanisms come from Apple's, Microsoft's, systemd's and the Wayland protocol documentation, read the same day.
