# Bip task list

This is the whole [design](docs/DESIGN.md) as tasks, in build order. Each task is one pull request a person can review in one sitting, and each names the proof that closes it. **A task is done when its proof exists, not when its code is written.**

`docs/DESIGN.md` still decides what bip does. When a task and the design disagree, the design wins and the task gets fixed.

- [How a task is closed](#how-a-task-is-closed)
- [Gaps the design leaves open](#gaps-the-design-leaves-open)
- [Groundwork](#groundwork)
- [Spikes](#spikes)
- [M1: launcher, hotkeys, scripts, clipboard](#m1-launcher-hotkeys-scripts-clipboard)
- [M2: files, calculator, the rest of the catalog, updates](#m2-files-calculator-the-rest-of-the-catalog-updates)
- [M3: extensions, cards, island](#m3-extensions-cards-island)
- [M4: keep awake, cleaning, mixer, switcher](#m4-keep-awake-cleaning-mixer-switcher)
- [M5: Windows](#m5-windows)
- [M6: Linux](#m6-linux)

## How a task is closed

1. One task is one pull request, with its id in the title. Small steps of one spike may share one. Aim for under 400 changed lines that a person has to read. Lockfiles and tables generated from public data do not count. If a task turns out bigger, split it here first. The parts keep its id and add a letter, as in `M1-24a`.
2. The proof comes from the last commit that changes behavior, and from a build of that commit. Only documentation, such as the ticked box, may follow it. A test that needs a crash or a hang switches it on with a test flag in that commit.
3. The proof shows the real app reacting to real events. Fakes count only where the task asks for a test.
4. Every proof has a control: the same steps where the result must not appear, such as the key pressed with bip quit, the setting switched off, or the test run without the change. A proof that would look the same if the task had failed proves nothing. When a task names no control, write one into it here before the code.
5. What happens outside bip needs a witness outside bip: `pmset -g assertions`, `pbpaste`, a file, a process id, or the front app from `lsappinfo info -only name "$(lsappinfo front)"`.
6. A live video is uncut, starts before the action and ends after the result. Hotkeys, focus, other apps, window materials and timing always need one. For anything that stays inside bip's own window, a run of `nsh test --target macos --headless` with a picture of each step counts as the video.
7. Recordings, screenshots and raw logs stay in the Amp thread. The pull request links to them and gives counts and results. This repository is public, so none are committed. Use made-up files and clipboard text.
8. A permission is proven with a signed package opened with `open`. Until `M1-04` is merged, follow the [packaging steps](docs/DESIGN.md#building-bip-needs-rust-and-the-nsh-tool-not-chromium) by hand. The owner grants each new bundle id its first permission.
9. A new setting gets its key, type and default written into the design before the code. The same task adds it to the schema and, once `M1-66` is merged, to the settings window.
10. The pull request ticks the box, and corrects the design if the work proved it wrong. If part of the proof is missing, the box stays open and the first line of the pull request says what is missing.
11. Only one task at a time may drive this Mac's keyboard, pointer or screen. [The rules for testing on this Mac](AGENTS.md#testing-on-this-mac) say how to put back what a test changed, and which tests run only in the test virtual machine from `G-4`.

| Proof | What it is |
| --- | --- |
| video | A recording made with `scripts/prove`, which posts real key events and shows each key, the time and the commit in the picture |
| shot | A screenshot, in light and dark when the task draws UI |
| log | A terminal transcript with each command and its output |
| number | A measurement with the workload, the two points it is timed between, the target if there is one, the sample count, the median and the 95th percentile. The 95th percentile decides unless the task says otherwise |
| test | An automated test that stays in the repository, shown failing without the change and passing with it. A failure to compile does not count |
| owner | A step or a choice only the owner can make, such as closing the lid or granting a permission. The agent prepares everything else first and records what happens |

Work from top to bottom. An id is only a name, so the order of the list counts and not the numbers. Tasks that touch different parts, such as the calculator and the settings panes, can run in parallel.

## Gaps the design leaves open

Breaking the design into tasks showed these holes. The named task settles each one in `docs/DESIGN.md` before it writes code, and the default holds unless the owner says otherwise.

| Gap | Default | Settled in |
| --- | --- | --- |
| Bip's own look is not designed | the owner picks one of three rendered directions | `M1-16` |
| The settings window belongs to no milestone | M1, and each later feature adds its own page | `M1-66` |
| The order of an exact name, a prefix, a word start and a hit inside a word is not written down | in that order | `M1-27` |
| Suggestions under the empty field have no count or rule | five, by frecency | `M1-35` |
| Script commands take arguments, but no header for them is defined | up to three `# bip.argument` lines, asked for in the palette | `M1-45` |
| The configuration has no names for favorites, aliases, hidden rows and quicklinks | tables in `config.toml` | `M1-36`, `M2-30`, `M2-31`, `M2-32` |
| A feature can be switched off, but nothing names the switch | `enabled` in the feature's own table | the first task of each feature |
| The sources of exchange rates have no key | `[calculator]` | `M2-22` |
| The island's order, its lines and its favorite apps have no keys | `[island]` | `M3-41`, `M3-42` |
| Keep awake has no keys for any or all conditions, the delay after unplugging, the pause while locked, a session when bip opens and moving the pointer | `[keep_awake]` | `M4-06`, `M4-08`, `M4-09` |
| The cleaning screen that stays visible, and your yes for Discord and Teams, have no keys | a table for each feature | `M4-25`, `M4-31` |
| The calculator's units, percent phrases, short city names and the single words that answer are not listed | each task writes its list into the design | `M2-16`, `M2-19`, `M2-21`, `M2-25` |
| "About 40" system actions, of which 12 are named | the owner approves a full list | `M2-27a` |
| An extension's engine stops when idle, but no time is given | 30 seconds, the same as `reopen_within` | `M3-04` |
| A widget can sit on a floating panel, but nothing says how it is placed or closed | leave it out until someone needs it | `M3-29` |
| The island shows the microphone state in a meeting, but no milestone or source has it | leave it out of M3 | `M3-40` |
| Web search through Claude or ChatGPT needs a "connected" provider, which is not defined | connected once bip has read its limits | `M3-49` |
| Windows has no code-signing certificate in the plan | unsigned until M5 decides | `M5-01` |
| A script command is an executable with a header, which Windows does not have | `.ps1` and `.cmd` with the same header | `M5-01` |

## Groundwork

- [ ] `G-1` NSH 0.10.1 for this repository. The Mac has 0.8.1 installed and the design pins v0.10.1. The repository pins the version and says how to get it.
  - Proof (log): `nsh --version` prints 0.10.1 inside the repository. A throwaway `nsh init --template mixed` app passes `nsh check` and `nsh test`, and a shot shows it open with `nsh run`. `nsh test --target macos --headless` takes a picture of it with nothing on the screen.
- [ ] `G-2` `scripts/prove`, the recorder every video uses. It posts real key and pointer events to the system, records a region of the screen and, when asked, the system's sound, and burns in each key, a clock and the commit. It reads the commit from the running app, and refuses an app built from another commit than the checkout's or from uncommitted changes. An app of someone else, such as Tinycast, shows as "no commit". `agent-desktop press` does not replace it, because by default it delivers keys to an app and not to the system, where a global hotkey listens.
  - Proof (video): the script presses ⌘Space and Tinycast opens. Control: the same run with posting switched off, where nothing opens. A log lists each event with its time, and one event is matched to its frame in the video. A test app from an older commit is refused, and a recording holds a test tone.
- [ ] `G-3` Pull request template: task id, what changed, proof, control, what is not verified.
  - Proof (shot): the pull request for this task, filled in from the template.
- [ ] `G-4` A macOS virtual machine for tests that restart, shut down or delete, made with `agent-desktop sandbox`. It holds made-up files and nothing personal. Make a second one with macOS 26 if that works, because this Mac runs 27.
  - Proof (log, owner): the owner finishes the first setup in the machine's window. After that an agent takes a screenshot in it, restarts it and takes another without help.
- [ ] `M1-16` Bip's look. Three directions for the palette, the ⌘K panel and the island, rendered in light and dark, plus an app icon. The island is black in all three. The chosen one goes into the design's styling section.
  - Proof (shot, owner): the three directions side by side, and the owner's choice quoted in the pull request.

## Spikes

Each spike is throwaway code in `spikes/<number>-<name>/`. Its last task writes the result into the design, removes the settled points from "What is not verified" and ticks the spike's box in the [plan](docs/DESIGN.md#plan-six-spikes-then-six-milestones). It also rewrites the tasks below that the result changes. A spike that disproves the design is a finished spike.

### Spike 1: NSH can draw bip on macOS

- [ ] `S1-1` A palette that never takes the app's place. An accessory app opens an NSH `popup` on a hotkey.
  - Proof (video): type in TextEdit, press the hotkey, type in the palette, press Esc, keep typing in TextEdit without a click. Repeat over a full-screen app. The log names TextEdit as the front app throughout, and the Dock shows no icon for the spike.
- [ ] `S1-2` An `AppView` inside another NSH window, as a native component. If that fails, a child window that follows the palette.
  - Proof (video): a card drawn by its own engine sits in the palette, takes a click and moves with the window. The log shows two engine threads.
- [ ] `S1-3` The card reloads when its file is saved.
  - Proof (video): a color changes on save while the palette stays open, and a syntax error keeps the old card and names file and line. Number: save to screen over 20 saves.
- [ ] `S1-4` The memory one engine costs, with the same card on two surfaces at once. There is no limit for now.
  - Proof (number): resident memory with 0, 1, 2, 4 and 8 engines, three runs each, and again after they stop.
- [ ] `S1-5` An engine with no window, as a background task needs. If that fails, one in a window that is never shown.
  - Proof (log): with no window open, the engine appends a line to a file every 5 seconds for 2 minutes. Control: the lines stop when the engine is stopped.
- [ ] `S1-6` The island window: over the notch, above the menu bar, with clicks passing through its empty area.
  - Proof (video): a click through the empty area opens a menu bar item, a click on the island's view is counted by the spike, and the island is gone while an app is in full screen. The log prints the notch rectangle from `cutouts`. Quit Vorssaint first.
- [ ] `S1-7` Hover and trackpad ticks on a panel that does not activate.
  - Proof (log, owner): hover enter and leave are logged while TextEdit stays in front. The owner rests a finger on the trackpad and says whether three light ticks and one firm one can be told apart. Control: a run with ticks off, in an order the owner is not told.
- [ ] `S1-8` A launchd agent that starts the app and brings it back.
  - Proof (log): `kill -9` gives a new process id, a panic on the engine thread gives a failing status and a new process id, and a normal quit stays quit for 60 seconds. The log ends with the agent unregistered and `launchctl print` not finding it.
- [ ] `S1-9` A script that runs without the app's permissions, through `responsibility_spawnattrs_setdisclaim`.
  - Proof (log, owner): the owner grants the packaged spike Full Disk Access. The same script reads a protected file when started plainly and is refused when started with the call.
- [ ] `S1-10` A rebuild signed with the Developer ID keeps its Accessibility grant.
  - Proof (log, owner): the owner grants it once. Two builds with different code hashes and the same identity both report the grant. Control: a build signed ad hoc does not.
- [ ] `S1-11` Verdict for spike 1. The owner decides from the memory numbers whether a card may sit on two surfaces.
  - Proof (log, owner): a table in the pull request with each assumption, its measured result and the task that shows it. The design changes wherever a result differs.

### Spike 2: hot reload that keeps state, in a packaged app

- [ ] `S2-1` A signed, packaged build with NSH's `dev` feature takes a module patch.
  - Proof (video): a counter in an unchanged component stands at 5, a color in another file changes on save, and the counter still says 5. `codesign -dv` shows the running app is the package. Control: whole-extension reload resets the counter.
- [ ] `S2-2` What the `dev` feature costs, and the verdict.
  - Proof (number): package size, launch time and memory of two packages that differ only in that feature. Log: `lsof -i` for the app's process shows whether it opens a port, and the pull request says why shipping it is safe or not.

### Spike 3: fff on the real home folder

- [ ] `S3-4` Bip's own exclude rules, through the Zig walker or a patch to fff. The other steps of this spike use them.
  - Proof (log): a made-up tree gives exactly the expected list. In the home folder, zero indexed paths contain `node_modules` or lie inside an app bundle, and any difference from `find` under the same rules is explained. Control: without the rules the count is above zero.
- [ ] `S3-1` Index the home folder in the main process. Time and memory have no limit for now.
  - Proof (number): file count, index time and peak memory over three runs, each a new process with no saved index. Counts only, no file names.
- [ ] `S3-2` Query speed at that size.
  - Proof (number): median, 95th and 99th percentile over 200 queries made from sampled names, a third of them with a typo, against the 30 ms target. Also the share of queries that have their file in the first five results, with and without a typo.
- [ ] `S3-3` The same index in a child process.
  - Proof (number): the `S3-1` and `S3-2` tables again, plus the main process's memory before the index, with it, and after the child exits.
- [ ] `S3-5` Verdict for spike 3: fff in process, fff in a child, or bip's own name index.
  - Proof (log, owner): all the numbers in one table, and the owner's choice.

### Spike 4: ⌘Tab and window pictures

Quit FinderTab first. Before `S4-4`, write down the command that switches the system shortcut back on.

- [ ] `S4-1` An event tap swallows ⌘Tab.
  - Proof (video, owner): ⌘Tab ten times shows the spike's panel ten times and macOS's switcher never, with the system's own shortcut logged as still on. Control: with the spike quit, macOS's switcher appears.
- [ ] `S4-2` A crash gives ⌘Tab back.
  - Proof (video, owner): in one uncut take the spike answers ⌘Tab, is ended with `kill -9`, and the next ⌘Tab is macOS's.
- [ ] `S4-3` Secure Input.
  - Proof (video, owner): with an empty password field focused and `IsSecureEventInputEnabled` logged as true, ⌘Tab opens macOS's switcher. After leaving the field it opens the spike's.
- [ ] `S4-4` The private call that switches the system shortcut off, with a guard that restores it.
  - Proof (video, owner): the shortcut is off, `kill -9` ends the spike, and the guard gives ⌘Tab back. The log reads the shortcut's state before, during and after.
- [ ] `S4-5` Window pictures by ScreenCaptureKit and by the private call.
  - Proof (shot, owner): a table of both methods against a normal, a minimized and a hidden window and one on another Space, using test windows with a large letter in each. The log says which prompts macOS showed the packaged spike.
- [ ] `S4-6` Verdict for spike 4: tap or private call, and which capture.
  - Proof (log): each route with its result. The system shortcut's state is the same as before the spike.

### Spike 5: one audio tap

Quit Vorssaint first.

- [ ] `S5-1` Tap one app and replay it at a chosen gain up to 200%.
  - Proof (number): a quiet test tone, measured in a separate recording of what reaches the output, at 0, 50, 100 and 200%. It is silent, −12 dB, 0 dB and +12 dB against the untapped tone, within 1 dB. A microphone confirms the silence at 0%, and a second app's level does not change.
- [ ] `S5-2` The tap opens no microphone.
  - Proof (log, owner): on a Bluetooth headset with a microphone, every input device reports not running while the tap plays, and the headset's sample rate stays the same. Control: the same check while a voice recorder runs reports one running.
- [ ] `S5-3` The delay on the built-in speakers. There is no limit for now.
  - Proof (number): the offset between the direct and the replayed click in a microphone recording, over 20 clicks.
- [ ] `S5-4` The delay on Bluetooth.
  - Proof (number, owner): the owner connects headphones. The same measurement, 20 clicks.
- [ ] `S5-5` A pause sent to the app that is playing.
  - Proof (video): Music pauses, then a browser video pauses, and the playback state read through `osascript` changes each time. Control: an app that was already paused stays paused.
- [ ] `S5-6` Verdict for spike 5. The owner decides from the numbers whether sliders work on Bluetooth.
  - Proof (log, owner): the measured delays, whether the pause works, and the owner's choice.

### Spike 6: a Quickshell palette on Omarchy

- [ ] `S6-1` An Omarchy 4.6 machine an agent can drive. This Mac is Apple Silicon and has no graphical VM app installed, so this task first settles whether Omarchy runs in a VM here or needs a real PC.
  - Proof (video): `SUPER + SPACE` opens the Omarchy menu. The log shows the Omarchy, Hyprland and Quickshell versions and whether the GPU is real or emulated.
- [ ] `S6-2` A QML palette that searches a stub daemon over the socket on every keystroke.
  - Proof (number): keystroke to drawn rows over 500 keystrokes against 8 ms, with 5,000 items in the stub.
- [ ] `S6-3` The memory of a second Quickshell process.
  - Proof (number): resident and proportional memory of both processes, three runs.
- [ ] `S6-4` Focus returns when the palette closes.
  - Proof (video): type in a terminal, open the palette, close it, keep typing. `hyprctl activewindow` names the terminal before and after.
- [ ] `S6-5` QML outside Quickshell's own folder reloads on save.
  - Proof (video): a color changes on save without a restart, and the process id stays the same.
- [ ] `S6-6` A key bound through bip's Lua file reaches a `GlobalShortcut` beside Omarchy's.
  - Proof (video): the bound key opens the palette and an Omarchy shortcut still works. Control: without the Lua file the key does nothing.
- [ ] `S6-7` Verdict for spike 6, including whether the Rust client plugin is built.
  - Proof (log): each question with its result.

## M1: launcher, hotkeys, scripts, clipboard

Done when bip answers ⌘Space, ⌥1 and ⌥2 every day, within the budgets. Until `M1-71`, a development build uses other keys, because Tinycast holds those.

### Skeleton and kernel

- [ ] `M1-01` The workspace: `App.tsx`, `nsh.json`, `ext/bip-native`, `crates/bip-core`, `crates/bip-platform` and `crates/bip-cli`, each with only what this task needs. The app has no Dock icon and a development bundle id. `AGENTS.md` gets the build and test commands.
  - Proof (log): `nsh check`, `nsh test` and `cargo test` pass from a fresh clone. Shot: the app's window is open and the Dock does not show it.
- [ ] `M1-02` CI on macOS 26, Ubuntu and Windows, after Nex's, with NSH pinned to 0.10.1. Ubuntu and Windows run the shared tests with fake backends, so no Linux code comes before M6.
  - Proof (log): a link to a green run on all three. Control: a link to a run on a temporary branch with one broken test, which is red.
- [ ] `M1-03` CI rejects a broken boundary: `bip-core` depending on NSH, a platform crate imported outside `bip-platform`, a view that branches on the OS, or a feature that takes its controls from outside `src/ui`.
  - Proof (log): four temporary commits, one per rule, each turn CI red with a message that names the rule.
- [ ] `M1-05` The kernel API: calls, state subscriptions and events, with fake platform backends.
  - Proof (test): a call, a subscription that receives a change, and an event that stops after its `Stop` handle is used.
- [ ] `M1-10` The data folder: SQLite with a schema version, forward migration, and logs.
  - Proof (test): a database from version 1 opens in version 2 with every row kept. A database that cannot be opened is reported and not deleted. The folder's mode is 0700.
- [ ] `M1-11` Load and merge `config.toml`, `config.d/`, `os/` and `hosts/`, with `BIP_CONFIG_DIR`.
  - Proof (test): one key set in all four places resolves in the documented order, and each value knows the file it came from.
- [ ] `M1-06` The socket: JSON lines, a version handshake, owner-only access, one running instance per profile.
  - Proof (log): a raw client calls and subscribes. A client with another protocol version is refused. The socket's mode is 0600. A second launch signals the first and exits, while a build with another bundle id runs beside it.
- [ ] `M1-04` `scripts/package.sh`: package, copy in the agent's plist and a `bip` that only prints its version, sign, sign again, verify. The entitlements and usage texts the design lists are in `nsh.json`.
  - Proof (log): `codesign --verify --deep --strict` passes and `Contents/Helpers/bip` runs. The packaged and the development app run side by side with separate data folders. Number: app size and clean build time.
- [ ] `M1-07` The NSH bridge over the same API: module functions, `Signal`, `Callback`.
  - Proof (test): one list of cases runs through the bridge and through the socket and gives equal results. Video: a value changed over the socket changes on screen.
- [ ] `M1-08` The `bip` command: `bip run <command>`, a version, and clear errors. The README says how to put it on your `PATH`.
  - Proof (log): it runs a command registered for the test. With the app closed it says so and exits with a failing status. After the README's step, plain `bip` from the packaged app works in a new terminal.

### Configuration

- [ ] `M1-12` Validation, `bip config check` and `bip config schema`.
  - Proof (log): a wrong type, an unknown key and one chord spelled two ways each name file and line and exit with a failing status. A good file exits 0. Both commands work with bip closed. Shot: an editor completes a key from the schema.
- [ ] `M1-09` Your login shell's environment, read once at launch, with `[env]` on top.
  - Proof (log): started with an empty environment, bip finds `claude` where the shell finds it, and `[env]` replaces one value. A shell profile that never returns does not delay the first answer on the socket.
- [ ] `M1-13` Live reload through symlinks, for files saved in place and files replaced by a rename. Only changed sections apply.
  - Proof (log): a stow-style symlinked file is saved by vim, then replaced by a script that renames a new file over it, and both changes apply at once. A broken save is logged with file and line, and the old setting stays.
- [ ] `M1-14` Writing settings back without touching the rest of the file.
  - Proof (log): `git diff` after one change shows one changed line, with comments and order intact. A value set in a host file changes there, and a symlink is still a symlink.

### Look and palette

- [ ] `M1-17` Tokens and window materials: `theme.json`, `src/ui/tokens.ts`, `windowMaterial()`, and an opaque fallback.
  - Proof (shot): one sample window in light, dark, unfocused and with Reduce Transparency on.
- [ ] `M1-18` The controls the palette needs: search field, row, key label, button, panel. Each has a `testID` and an accessibility label.
  - Proof (shot): a sheet with every control in every state. Test: a check fails on a raw hex color or a `dark:` variant outside the tokens, and on a control without its `testID` or label.
- [ ] `M1-27` The provider trait, the in-memory catalog and the `neo_frizbee` matcher. Write the order of matches into the design first.
  - Proof (test): with one source and no history, an exact name comes before a prefix, a prefix before a word start, and a word start before a hit inside a word. A query with one typo still finds its row. Number: 5,000 items scored in under 1 ms at the 95th percentile.
- [ ] `M1-20` The palette window: made at launch, shown on demand, centered with its top 18% down, on the display under the pointer.
  - Proof (video): a command over the socket opens it on each of two displays and over a full-screen app, and it does not move or resize while typing. The log's window frame matches the 18% rule on both displays. With a shell profile that never returns, it still opens at once.
- [ ] `M1-37` `[hotkeys]` registers with the system, and a key can run any palette command. Editing the table changes only the edited lines, and a UI reload drops none.
  - Proof (video, owner): in one take, a line is changed in the file, the new key works at once and the old one types its character again. The key still works during a UI reload and with the Russian layout on. The log names only the changed line. The owner repeats it once on the real keyboard.
- [ ] `M1-15` `scripts/demo`: the development build on made-up configuration and data, so recordings hold nothing private. Later tasks add their own made-up entries to it.
  - Proof (shot): the palette on the demo profile. Log: `~/.config/bip` and the installed app's data folder are the same before and after, by file list and checksums.
- [ ] `M1-19` `theme.toml` overrides merge over the built-in theme and reload, and bip follows the system's light and dark.
  - Proof (video): saving one color changes the open palette, and switching the system's appearance changes the rest.
- [ ] `M1-22` The result list: arrow keys, Enter, selection, scrolling, and the "nothing matches" state. Return and arrows go to an input method while it composes.
  - Proof (video): 200 demo rows moved through by keyboard, then a query with no match. Second recording: a Japanese or Chinese word composed in the search field.
- [ ] `M1-21` Closing and focus. Esc clears the text, then goes back, then closes. A click outside or the hotkey also closes it.
  - Proof (video): Esc, from a view opened by a demo row, takes its three steps. Esc and the hotkey both return to TextEdit, where typing continues without a click. A click on another app closes the palette and lands in that app.
- [ ] `M1-26` Toasts and HUDs that never take focus.
  - Proof (video): a broken save of `config.toml` shows a toast with file and line while TextEdit keeps receiving typed text.
- [ ] `M1-24a` A row's actions come from the kernel with the row, and their keys work with no panel open. One test compares each kind of row with the design's table of actions, and every task that adds a row extends it.
  - Proof (test): the bridge and the socket return the same actions and keys for a demo row. Video: one action runs by its key.
- [ ] `M1-24b` The ⌘K panel: search, keys, submenus, Esc.
  - Proof (video): on demo rows, one with a submenu: open, search, enter the submenu, leave it, run an action, and close the panel with ⌘K.
- [ ] `M1-25` ⌘K and letter keys with the Russian layout on.
  - Proof (video): the menu bar shows the Russian layout while ⌘K and one letter action work.
- [ ] `M1-23` The palette comes back as it was within `reopen_within`, and clean after that or after an action.
  - Proof (video): reopened at 20 seconds with text and row kept, at 40 seconds clean, after an action clean, and with `"0s"` always clean.

### Apps and ranking

- [ ] `M1-28` Finding apps on macOS, with their translated names, and watching the folders.
  - Proof (log): the app count equals a count made with shell tools over the same folders, and Safari is in it. A test app is found by its translated name. Video: that app, copied into `/Applications`, appears in results and leaves when deleted.
- [ ] `M1-29` App rows: open, show in Finder, show info, show package contents, copy path, name and bundle id.
  - Proof (video): each action once. `pbpaste` prints each copied value.
- [ ] `M1-30` Running apps: a mark on the row, and hide, quit, force quit and restart.
  - Proof (video): each action on a test app, with its process id logged before and after. An app with an unsaved document is not lost by quit or restart.
- [ ] `M1-31` Uninstall moves an app to the Trash, after a question.
  - Proof (video): Cancel leaves the test app in place. Confirming puts it in the Trash, and its support files stay.
- [ ] `M1-32` Ranking learns from what you pick, by recency, frequency and query.
  - Proof (test): fixed clock and history give the expected order, including decay. Video: the second result picked twice for one query moves to first, and still is after a restart.
- [ ] `M1-33` Wrong keyboard layout. The typed text and the same keys on a US layout are both scored, with key positions read from the layouts that are switched on.
  - Proof (video): `ыфафкш` finds Safari with the Russian layout on. Test: a Russian app name still matches as typed, and a second non-Latin layout works too.
- [ ] `M1-34` Two-step answers: catalog rows in the same frame, slow sources behind a generation number.
  - Proof (test): a fake provider that answers after 300 ms never moves the selected row, and an answer for an old query is dropped. Control: the first fails when the selection is not kept, the second when the generation check is removed.
- [ ] `M1-35` Suggestions under the empty field.
  - Proof (video): an app used three times appears there. Shot: a new profile with no history.
- [ ] `M1-38` An app's key: focus it, hide it when it is in front, launch it when it is not running.
  - Proof (video): the four cases, including an app with no windows, which opens one. The front app is logged after each press.
- [ ] `M1-36` Hide a row from search, bring it back by deleting its line in `config.toml`, and reset its ranking.
  - Proof (video): the row disappears from results and its hotkey still works. It returns with the line gone. The reset holds after a restart.

### More about hotkeys

- [ ] `M1-40` Record a key from ⌘K. It warns when another binding has it and writes the line. A key in `[hotkeys]` wins over an action's key.
  - Proof (video): record, conflict warning, record another, use it. `git diff` shows the one new line. An action whose key is now taken shows none in the panel.
- [ ] `M1-41` A key that another app holds stays in the file, and a toast says so. First find out what macOS reports, because Apple's header contradicts itself, and write it into the design.
  - Proof (log): two signed test programs take the same key in both orders, each normally and exclusively, with the result of every registration and which program gets the key. Video: bip starts while another program holds the key and shows the toast. Once that program quits and the configuration reloads, the key works.
- [ ] `M1-42` Hotkeys under Secure Input.
  - Proof (video, owner): bip's key works while an empty password field has focus, with `IsSecureEventInputEnabled` logged as true. The owner repeats it once on the real keyboard.

### Script commands

- [ ] `M1-62` One place that knows each permission's state, including Accessibility for the entire Mac against chosen apps.
  - Proof (log, owner): the reported state next to System Settings for not granted, chosen apps and entire Mac. The change is noticed without a restart. On macOS 26, which has no choice of apps, the older check reports both states right.
- [ ] `M1-46` Scripts run without bip's permissions unless the header opts in, after one question. The kernel runs a test script here, before scripts become rows.
  - Proof (log, owner): with Full Disk Access granted to the packaged bip, the script is refused a protected file without the header and reads it with the header. Video: Cancel runs nothing, the question appears once, and again after the file changes.
- [ ] `M1-43` A script in `commands/` becomes a row from its header and runs in `silent` mode.
  - Proof (video): a file is dropped in, appears, runs and leaves its mark in a test file. Editing its title changes the row. A key in `[hotkeys]` runs it too, and plain `bip` works inside it.
- [ ] `M1-44` `hud` and `output` modes.
  - Proof (video): the last line in a HUD, live output line by line in a view, and a script that fails, with its status and error shown.
- [ ] `M1-45` Arguments. Write the header into the design first.
  - Proof (video): a script asks for two values and prints both, one of them `$(touch /tmp/bip-injected) "x y"`. The log shows that no such file exists.
- [ ] `M1-47` Script actions: edit, copy path, show in Finder.
  - Proof (video): each one. `pbpaste` prints the path.

### Clipboard history

Capture is dangerous before its filters exist, so they come first.

- [ ] `M1-51` macOS's own pasteboard permission: explain it when clipboard history is first opened, open the setting, notice the change. Nothing is read before that.
  - Proof (video, owner): a new bundle id from the first alert to "always allow". The log answers which read triggers the alert: the count, the types or the data.
- [ ] `M1-50` What is never stored: concealed and transient copies, copies from `ignore_apps`, bip's own writes. This filter exists before anything is stored.
  - Proof (test): a stand-in store receives none of the four kinds. Control: it receives the same copies without their marks, and with the app off the list.
- [ ] `M1-61a` `max_item`, checked before anything is stored.
  - Proof (test): text and an image just under the limit, at it and just over it.
- [ ] `M1-48` Capture from launch, with every format the source offered, behind the two filters above.
  - Proof (log): text, styled text, an image and two files copied together are copied two seconds apart. The stored types, and the checksum of each, equal those on the pasteboard, and the two files are one entry. A copy made while the UI reloads is stored. A copy that a filter rejects leaves no row and no file, and still pastes as usual.
- [ ] `M1-49` Kinds: text, link, email, color, image, files.
  - Proof (test): a table of samples with near misses, such as a sentence that contains a link.
- [ ] `M1-52a` Searching the store: text, order and type filter. The index needs three characters, so a shorter search reads the text itself.
  - Proof (test): searches of one, two and three characters, in English and Russian, find the right entries among 10,000. Number: the time for each length.
- [ ] `M1-52b` The history view: list, preview, search and type filter, on its own hotkey.
  - Proof (video): open by hotkey, search, filter to images. Number: keystroke to rows over 10,000 entries, next to the 8 ms budget for catalog rows.
- [ ] `M1-53` A repeated copy moves its entry to the top. A pinned entry keeps its place.
  - Proof (video): copy an old text again, and pin one. The row count in the database does not grow.
- [ ] `M1-54` Enter pastes into the app you came from with its formatting, and ⌘Enter copies.
  - Proof (video): styled text lands in TextEdit with its bold and color, then the same entry pasted as plain text. Control: ⌘Enter changes nothing in the document.
- [ ] `M1-55` When bip cannot paste, it leaves the entry on the clipboard and says why.
  - Proof (video, owner): without Accessibility, with it granted to other apps only, in a password field, and after the target app quit. `pbpaste` prints the entry each time.
- [ ] `M1-56` More ways to paste, and edit: paste and keep open, paste an image as PNG, edit, rename.
  - Proof (video): each one. The edited text is what gets pasted.
- [ ] `M1-57` Delete one, the last 5 minutes to 24 hours, or everything, which asks first.
  - Proof (video): each one. The database and the image folder hold the expected counts, and pins survive the timed delete.
- [ ] `M1-58` Open, show in Finder, Quick Look and share.
  - Proof (video): each one on a link, an image and a file.
- [ ] `M1-59` Copy the text or QR code in an image, read only when asked.
  - Proof (test): a stand-in reader is called zero times while 20 images are captured and previewed, and once per request. Video: both actions on test images, with `pbpaste` printing the known text.
- [ ] `M1-60` `keep`: history ages out by the limit you chose.
  - Proof (test): with a fixed clock, each limit deletes what is older by one second, keeps what is younger by one second, keeps pins, and removes the image files. A month is 30 days, and choosing a shorter limit deletes at once.
- [ ] `M1-61b` Copied files that are huge, moved or deleted.
  - Proof (log): a 5 GB sparse file adds under 10 KB to the data folder. Shot: the entry of a deleted file says so and cannot be pasted.

### Settings, restarts and first run

- [ ] `M1-69` Quit as a palette row.
  - Proof (video): by keyboard. The log shows exit status 0.
- [ ] `M1-66` The settings window, opened from a palette row: the palette's key and `reopen_within`, each showing the file that sets it.
  - Proof (video): a setting changed in the window changes the file, and one changed in the file changes the window. A value from a host file shows that file's name and is written there.
- [ ] `M1-67` Settings pages for hotkeys and clipboard history, with the disk space history takes. A key that failed to register is marked.
  - Proof (video): change the retention and a hotkey. The size shown matches the history's database and images within 5%. The mark on a failed key goes when the key works.
- [ ] `M1-63` The launchd agent in the packaged app starts bip at login and after a crash. Opening bip by hand hands over to it.
  - Proof (log, owner): after logging out and in, bip answers its hotkey without being opened. `kill -9` brings back a new process id with hotkeys working, and Quit stays quit. Opened from Finder, the running copy is launchd's. With the agent off in Login Items, bip still opens and says it will not restart. Control: with the agent unregistered, nothing starts at login.
- [ ] `M1-64` A dead UI ends the app with a failing status, so launchd restarts it. So does any other exit that nobody asked for.
  - Proof (log): a test build panics on the shell's engine thread, exits with a failing status and comes back. Control: without the hook the process stays up with a dead window.
- [ ] `M1-65` Crash loops: the start marker, the count of starts after a crash, and the end after five in ten minutes.
  - Proof (log): a build that crashes 3 seconds after launch is restarted until the fifth start that finds a crash, which exits with status 0 and stays down. It shows a notification where they are allowed and asks for nothing where they are not. Opened by hand, it shows the last error. A build that runs 25 seconds clears its marker.
- [ ] `M1-68` First run: choose the palette's key, with a link to Spotlight's shortcut setting.
  - Proof (video): an empty configuration folder to a working palette, and the resulting file holds one line under `[hotkeys]`.

### M1 is done

- [ ] `M1-70` `scripts/bench` and the budgets: hotkey to palette 50 ms, keystroke to catalog rows 8 ms, 0% CPU at rest, 150 MB at rest. 0% means under 0.1% of one core.
  - Proof (number): 100 openings, 1,000 keystrokes, and 10 minutes at rest on a release build with 5,000 rows and 10,000 clipboard entries. Times run from the posted key to the frame on screen, and one opening is checked by counting frames in a video. A missed budget keeps this box open until it is met or the owner changes it.
- [ ] `M1-71` The owner's four keys, with Tinycast quit.
  - Proof (video, owner): ⌘Space, ⇧⌘C, ⌥1 and ⌥2 on the installed app, then one working day of the owner's own use, with the restart count and errors from bip's log.

## M2: files, calculator, the rest of the catalog, updates

Done when Tinycast is uninstalled.

### File search

- [ ] `M2-02` `roots`, `hidden` and the default excludes.
  - Proof (test): a made-up tree with `node_modules`, a cache folder, a photo library, an app bundle, `.zshrc` and a dotfile inside a git folder gives exactly the expected list, with `hidden` off and on.
- [ ] `M2-01` The `FileSearch` trait and the engine spike 3 chose, indexing in the background.
  - Proof (video): the palette answers at full speed while the first index is built. Log: for the made-up tree, the index holds exactly the files `find` lists under the same rules.
- [ ] `M2-03` Warm start from a saved snapshot, then a rescan.
  - Proof (log): a file created and one deleted while bip was closed are right after launch. Number: launch to first file result, with and without the snapshot.
- [ ] `M2-05` Bip's re-rank by location and kind, learning from what you open, merging of several roots, and the wrong-layout form of the query.
  - Proof (test): fixed trees with an expected order. A file opened twice ranks above an equal match, also after a restart. A file typed on the Russian layout is found.
- [ ] `M2-06` The Search Files view: results and a preview with name, place, kind, size and dates.
  - Proof (video): open, type with a typo, move through results. The preview's size and dates match `stat`.
- [ ] `M2-04` The index follows changes while bip runs.
  - Proof (video): a file is created, renamed and deleted, and the open result list follows each time.
- [ ] `M2-07` Files in the main list: up to five, below apps and commands, from the third character.
  - Proof (video): two characters show none, three show them, and the selected row does not move when they arrive.
- [ ] `M2-08` Enter shows in Finder and ⌘Enter opens, with `enter = "open"` swapping them. Also Open With, Quick Look, copy or paste the file, copy path and name.
  - Proof (video): each action, both ways round for Enter. `pbpaste` prints the copied values.
- [ ] `M2-09` Duplicate, share, open in the terminal, show hidden files, move to Trash.
  - Proof (video): each one on test files, with a folder listing before and after.
- [ ] `M2-10` File search without Full Disk Access.
  - Proof (video, owner): a new bundle id indexes the home folder with the permission missing, with chosen folders only, and with all of it. The log gives the number of protected folders absent each time and how many prompts macOS showed.
- [ ] `M2-11` The file budget: 30 ms at the 95th percentile on the owner's home folder.
  - Proof (number): 500 keystrokes in the release build, plus the memory the index adds and CPU at rest over 10 minutes.

### Calculator

`crates/bip-calc` is written from the design and the reference notes only. Expected values in its tests come from a named outside source, never from the engine.

- [ ] `M2-12` The crate: inputs, results, and how an answer is written. Ten significant digits, groups of three, exponent form above 2^53, nothing on overflow.
  - Proof (test): both sides of each limit. CI fails when the crate uses a clock or the network, including the standard library's.
- [ ] `M2-13` Arithmetic: precedence, brackets, powers, half-typed input.
  - Proof (test): 10,000 generated expressions agree with Python to ten digits. Every prefix of ten long expressions gives an answer or nothing, never an error.
- [ ] `M2-15` Numbers in your region's format, in and out. The crate stays English, and its caller translates.
  - Proof (test): the same sums in US, German, French and Russian formats. An ambiguous number gives no answer.
- [ ] `M2-16` Units, from the SI definitions. List them in the design first.
  - Proof (test): at least one conversion per unit against a published value, with its source beside it. There and back returns the start.
- [ ] `M2-17` Arithmetic on amounts with units.
  - Proof (test): `10kg + 500g`, a speed, an area, and kilograms plus meters, which is an error.
- [ ] `M2-14` The answer in the palette's first row: Enter copies, ⌘Enter pastes, a trailing operator keeps the last answer, a real mistake says so.
  - Proof (video): `2^32`, then `2^32 +`, then `10kg + 5m`, then an answer pasted into TextEdit. After Enter, `pbpaste` prints 4,294,967,296 in the US format and 4 294 967 296 in this Mac's own.
- [ ] `M2-18` Number bases.
  - Proof (test): decimal, hexadecimal, binary and octal against Python, including 0 and 2^53.
- [ ] `M2-19` Percent phrases: `20% of 50`, `50 + 10%`, `50 - 10%`, `15 is what % of 60` and `120 to 150 in %`. Add them to the design first.
  - Proof (test): they give 10, 55, 45, 25% and 25%, and each still answers with other numbers worked out by hand.
- [ ] `M2-20` Dates: `days till 9 april`, a date plus or minus a span, week number, day of the year.
  - Proof (test): fixed times on both sides of midnight, a leap day, a year's end and a clock change, against Python's `datetime`.
- [ ] `M2-21` Time zones from the IANA database: `5pm london in sf`. List the short city names, such as `sf`, in the design first.
  - Proof (test): ten city pairs in January and in July, and one in the weeks when only one side has changed its clocks, against `zdump`.
- [ ] `M2-22` Exchange rates, crypto included: fetched at most once a day, cached on disk, sources replaceable. Check both sources' terms first.
  - Proof (log): the first launch fetches and a second launch does not. With the source addresses pointing at a closed port, the saved table answers. A server that returns garbage leaves the last good table. Crypto rates are fetched by date, and the mirror answers when the main address does not.
- [ ] `M2-23` Currency phrases, and your own currency when you name none.
  - Proof (video): `120 usd in eur`, `1 btc in usd`, `100 usd` in UZS, an amount in UZS shown in USD, and `100 usd` in EUR once `currency` says so. Log: the same results worked out with `jq` from the saved table.
- [ ] `M2-24` Calculator history and the answer's ⌘K actions.
  - Proof (video): each action. A refresh of the rates changes the table's time.
- [ ] `M2-25` No answer where nobody asked for one. Of single words, only `today`, `tomorrow`, `yesterday`, `now` and `time` answer, which this task adds to the design.
  - Proof (test): 1,000 app names, file names and plain words give no answer card.

### System settings and actions

- [ ] `M2-26` System Settings panes as rows.
  - Proof (log): the row count equals the number of settings extensions counted in the shell. Video: ten panes open the right page.
- [ ] `M2-27a` The full list of system actions, each with the call it uses, approved by the owner and written into the design.
  - Proof (owner): the approved list.
- [ ] `M2-27b` The actions that ask nothing and use public calls.
  - Proof (video): each one once, with the system state read before and after where macOS reports it. Eject is tested on a disk image made for it, with no other external disk connected.
- [ ] `M2-27c` The actions that ask nothing and need a private call or Automation, such as lock and appearance.
  - Proof (video, owner): each one once, with the system state read before and after where macOS reports it.
- [ ] `M2-28` "Are you sure?" for empty Trash, quit all, restart, shut down and log out, from a hotkey too. `confirm` changes the list.
  - Proof (video): in the test VM, with a test file in its Trash, each action is cancelled once and confirmed once. The recording runs outside the VM. The VM's `last` shows the restart, the shutdown and the logout. Control: with an action taken off the list, no question appears.
- [ ] `M2-29` An action macOS refuses says so.
  - Proof (video, owner): with Automation denied, the appearance action reports that it failed and the appearance stays the same. Control: with Automation allowed it changes, and is changed back.

### Rows you make yourself

- [ ] `M2-30` Favorites: add, remove, move, shown under the empty field.
  - Proof (video): add two, swap them, restart bip, same order. `git diff` shows the change in the configuration.
- [ ] `M2-31` Aliases.
  - Proof (video): a two-letter alias puts its row first over a better name match.
- [ ] `M2-32` Quicklinks with placeholders: argument, clipboard, date.
  - Proof (test): each placeholder with spaces, `&` and Cyrillic text gives the right address. Video: one with an argument opens in the browser.
- [ ] `M2-33` Create, edit, duplicate, pin and delete quicklinks, copy their link, open them with another app, and save a file as one.
  - Proof (video): each action, then the same quicklink changed by hand in the file and updated on screen.
- [ ] `M2-34` Site shortcuts `g`, `yt`, `gh` and `tr`.
  - Proof (video): `yt lofi` opens YouTube's results. A shortcut that was removed does nothing.
- [ ] `M2-35` Search the Web, with `[web_search]`.
  - Proof (video): Google by default, then a custom address with `{query}`, with the opened address logged.

### Emoji

- [ ] `M2-36a` The emoji table from Unicode and CLDR, and its search.
  - Proof (test): the table equals the fully-qualified rows of Unicode's own test file for the same version. Search finds an emoji by name and by keyword.
- [ ] `M2-36b` The emoji grid.
  - Proof (video): search, then arrow keys in four directions.
- [ ] `M2-37` Emoji actions: paste, copy, keep open, skin tone, pin, keywords, copy the code.
  - Proof (video): each one, pasted into TextEdit. `pbpaste` prints the code points with the chosen skin tone.

### Links

- [ ] `M2-38` `bip://` links that open a bip screen, and the action that copies a row's link. Every other link is refused until the next task.
  - Proof (video): a link clicked in a browser opens the view, both with bip running and with bip closed. A link that would run a script does nothing.
- [ ] `M2-39` A link that carries text or acts outside bip asks first: Cancel, Run Once, Always Allow.
  - Proof (video): from a test web page, Return cancels, Run Once asks again next time, and Always Allow does not. The same command with other input asks again. Test: malformed and oversized links run nothing.

### Updates

- [ ] `M2-41` Check once a day, download in the background, the "Restart to Update" row, and `mode`.
  - Proof (video): with a test feed on this Mac, an installed older package finds the newer one and shows the row. Log: `ask` does not install by itself and `off` makes no request.
- [ ] `M2-43` A bad update changes nothing.
  - Proof (log): an archive with one changed byte and a manifest signed with another key are both refused, and the old version keeps running.
- [ ] `M2-42` Installing at a quiet moment. The conditions for features from M4 join in `M4-56`.
  - Proof (test): each condition alone holds the update back. Log: a real update from one version to the next, with launchd owning the new process, hotkeys working and the Accessibility grant kept.
- [ ] `M2-40` The first release: signed, notarized, with a signed manifest on GitHub Releases. The owner approves before anything is published.
  - Proof (log, owner): `spctl -a -vv` accepts the downloaded app and `stapler validate` passes. A macOS user account that never ran bip opens it.

### M2 is done

- [ ] `M2-44` Tinycast is uninstalled, by the owner.
  - Proof (video, owner): one take through file search, a calculation, a currency, a settings pane, a system action, a quicklink and an emoji on the installed app, with Tinycast gone from `/Applications`. The owner names anything missed.

## M3: extensions, cards, island

Done when a card's TSX changes on screen as you save it, and the island shows a finished Amp thread. Vorssaint's island is off from here on.

### Extension host

- [ ] `M3-01` The manifest: read it, validate it, and list its commands without running any of its code.
  - Proof (video): a folder dropped into `extensions/` adds its command to the palette. Log: no engine started. A broken manifest names file and line.
- [ ] `M3-02` The bundler: TSX to one module on a background thread, with npm packages.
  - Proof (test): an extension of several files and one npm package bundles. A syntax error and a missing import each give file and line. A package that needs a missing Node built-in is refused, with both names in the message.
- [ ] `M3-11` The `@bip/api` package, the host channel under it, and the `api` version.
  - Proof (log): an extension asking for `api = "2"` is refused with a clear message. CI fails when something in `extensions/` imports from outside `@bip/api`.
- [ ] `M3-10` The kernel checks every call against `[access]`, and bip asks once when that table appears or changes.
  - Proof (video): the question on first load and after adding a program. Test: one table lists every API call with the entry it needs, or "none". A call missing from the table fails the test, and a call that needs an entry is refused without it.
- [ ] `M3-09` NSH's own network, clipboard and other features are limited to what the manifest asked for.
  - Proof (test): `fetch`, `WebSocket` and a `<WebView>` reach a listed host and are refused another. NSH's `Clipboard` is refused even with `clipboard = true`. Control: without bip's declaration these calls go through.
- [ ] `M3-03` `<ExtensionSurface>` and commands in `view` mode, mounted the way spike 1 settled.
  - Proof (video): a command opens a view with a text field, a virtualized list and a `Canvas`, all usable by keyboard. Esc goes back.
- [ ] `M3-04` Engines start when a surface shows and stop after an idle time, which this task writes into the design. Commands in `action` mode run with no view.
  - Proof (log): the engine count with the palette closed, open, on an extension view, and after the idle time. Memory returns to within 5 MB of the start after 50 openings.
- [ ] `M3-14a` `state`: the kernel holds the value.
  - Proof (test): a value survives the replacement of its engine, and a second engine receives a change.
- [ ] `M3-05` Reload on save. `bip.state()` survives, and an error keeps the old version on screen.
  - Proof (video): in one take, a color changes on save, a counter in `bip.state()` keeps its value, a syntax error shows a toast with file and line over the working old version, and the fix loads.
- [ ] `M3-06` Module patches that also keep component state. Skip this task if spike 2 failed.
  - Proof (video): a plain signal in an unchanged component keeps its value across a save, in the packaged app.

### Extension API

Each task adds one area to `@bip/api` with its types, and one small test extension that uses it.

- [ ] `M3-12` `exec` and `spawn`, with your shell's environment and without bip's permissions.
  - Proof (test): streamed output, input, exit status and a program that is not listed. Log (owner): the protected-file check from `M1-46`, from an extension, without `inherit_permissions` and with it.
- [ ] `M3-13` `fs`: read, write, list, watch.
  - Proof (test): paths inside the table work. `..`, a symlink that leads out, and a file next to an allowed folder with a longer name are refused.
- [ ] `M3-14b` `storage` and `secrets`.
  - Proof (log): a stored value survives a restart, a secret is in the keychain and in none of bip's files, and one extension cannot read another's.
- [ ] `M3-15` `clipboard`, behind `clipboard = true`.
  - Proof (video): an extension lists history and pastes an entry into TextEdit. Without the line it gets an error.
- [ ] `M3-16` `apps`: list, launch, focus, and changes of the front app.
  - Proof (log): across ten switches, the front app the extension reports is the one `lsappinfo` reports.
- [ ] `M3-17` `launcher`: push a view, toast, HUD, close, and ⌘K actions for its rows.
  - Proof (video): each one.
- [ ] `M3-18` `search`: a provider that answers as you type.
  - Proof (video): results from a provider that takes 500 ms join without moving the selected row. Log: old queries are dropped.
- [ ] `M3-21` `ui`: bip's components and your theme inside an extension.
  - Proof (shot): an extension view beside a bip view, in light and dark and with a changed `theme.toml`.
- [ ] `M3-24a` Manage Extensions: state, memory, last error and log, with disable and enable.
  - Proof (video): each action. Disabling one stops its engines in the log.
- [ ] `M3-20` `hotkeys`: an extension offers an action, and a line with `ext:<extension>/<command>` in `[hotkeys]` gives it a key.
  - Proof (video): the key runs the command with the palette closed, and is free again after the extension is disabled.
- [ ] `M3-24b` Manage Extensions: reload and remove.
  - Proof (video): both on a test extension. After Remove, its folder, rows and engines are gone.

### Cards

- [ ] `M3-25` The card row under the search field: equal height, widths in twelfths, one row or two, gone from the first character.
  - Proof (shot): every allowed layout and two rows. Test: a row that does not add up to twelve is refused with file and line. Video: the row goes with the first character and is back when the field is empty.
- [ ] `M3-26` Cards from the keyboard: ↑ into the row, arrows between cards, Enter to press.
  - Proof (video): the whole path with no pointer, then a click on part of a card.
- [ ] `M3-27` Make a card larger or smaller, move it, remove it, open its settings, hide all cards and bring them back, from ⌘K. A card's own actions are in the panel too.
  - Proof (video): each action. `git diff` shows only the card settings changing.
- [ ] `M3-28` A card works only while it is on screen, and follows Reduce Motion.
  - Proof (log): with the palette closed no card engine runs and no card timer fires for 10 minutes. Video: the same press with Reduce Motion off and on.
- [ ] `M3-07` The limits of an engine: 2 seconds per call and 256 MB of heap.
  - Proof (video): a press that starts an endless loop is cut off after 2 seconds, and a card that keeps taking memory is stopped, each with a message. The palette, its hotkey and a second card keep working. The log says what each card does afterwards.
- [ ] `M3-08` A crash in an extension.
  - Proof (log): a panic in one engine stops that surface only, and bip's process id stays the same. After a native crash in two starts in a row, the third runs with extensions off and a toast, and they come back one at a time. After five in ten minutes bip stays down, and opened by hand it shows the last error with extensions off.
- [ ] `M3-23` `bip ext new` and `bip ext reload`.
  - Proof (video): from an empty folder to an edited card on screen, using only the command and an editor. Shot: the editor completes the API.
- [ ] `M3-29` Widgets on a floating panel. First decide with the owner whether to build it.
  - Proof (owner): the decision, written into the design. If yes, the design gets its placement and this line is split into tasks.

### Dynamic island

- [ ] `M3-35` Activities with a start, updates and an end, and which one gets the compact slots.
  - Proof (test): needs-you beats progress, progress beats ambient, and ties are stable. A finished activity leaves after `finished_for`.
- [ ] `M3-30` The island's window: solid black, on the notch, or a pill at the top center without one, and on the main display while the lid is shut.
  - Proof (shot): the notch display and a display without one. Video (owner): the lid closes with an external display connected and the island moves there.
- [ ] `M3-36` Compact and expanded views. Expanding grows the black shape into a bigger black island with its content, as on an iPhone.
  - Proof (shot): both with one, two and five items, over a light and a dark desktop. Video: a test command expands and closes it, and no window frame changes, by the log.
- [ ] `M3-31` An empty island takes no click from anything else.
  - Proof (video): menu bar items beside the notch open with the island empty, compact and expanded. On a display without a notch, a click at the pill's place reaches the menu bar while nothing shows.
- [ ] `M3-32` Gone in full screen, on that display only, unless `full_screen = "show"`.
  - Proof (video): Safari in full screen, a video player with its own full screen, and an activity that ends meanwhile. A current message appears on leaving. With `"show"` the island stays.
- [ ] `M3-33` Opens after a quarter second of rest, also on an empty notch, and closes when the pointer leaves. A click opens it at once. With `open_on = "click"` only a click opens it, and a click elsewhere closes it.
  - Proof (test): fixed clock, with 240 ms, 260 ms and three passes of 100 ms. Video: a pass to the menu bar does not open it, and resting does. With `"click"`, resting does nothing and a click expands it.
- [ ] `M3-34` The trackpad ticks that lead to the opening, as spike 1 settled them.
  - Proof (owner): the owner feels them with a finger on the trackpad, and not with `haptics = false`. Log: the time of each tick.
- [ ] `M3-37` `bip island push` and `bip island end`, and `island` in the API.
  - Proof (video): a shell loop moves a progress bar to the end and closes it with a result. An extension does the same.
- [ ] `M3-14c` `state` across surfaces: one card in the launcher and in the island.
  - Proof (video): a value changed in one shows in the other, while a plain signal stays where it is. If spike 1 allows one surface only, the second place is refused with a message.
- [ ] `M3-19` `[[background]]` tasks on a timer.
  - Proof (log): the task runs once per interval over ten intervals, with its widget on two surfaces and again with none visible.
- [ ] `M3-38` Progress and result of script commands.
  - Proof (video): a slow script from the palette shows in the island and ends as passed, then one ends as failed.
- [ ] `M3-39` A short note when something is copied.
  - Proof (video): a copy shows it. A copy that history must not store shows nothing.
- [ ] `M3-40` Modules that lead while their app is in front, through `when`, and `bip island push --when` for scripts.
  - Proof (video): switching between two apps swaps the first slot each time. An activity that needs you still comes first.
- [ ] `M3-41` Clicks in the open island: an activity opens its source, and a favorite app launches.
  - Proof (video): both. A click on the black around them does nothing.
- [ ] `M3-42` `[island]` orders the modules and switches each line or all of it off.
  - Proof (test): each switch removes its line only, and a changed order shows in the island. Log: with the island off, it has no window and no timer.

### Dev servers

- [ ] `M3-43` The list of your programs that listen on a port, plus the names in `processes`.
  - Proof (video): a Node server on port 8123 appears in the expanded island and goes when it stops, and a listed program without a port appears too. Log: the rows match `lsof` after the documented filter, a server inside an app bundle is left out, and nothing runs while the list is hidden.
- [ ] `M3-44` Open, copy the address, stop after a question, force stop.
  - Proof (video): each one, with the process id gone from `ps` after a stop. A server that ignores the first signal needs force stop.

### AI limits, Amp and sounds

- [ ] `M3-45` The AI Usage extension, which ships inside the app, reads ChatGPT's limits through `codex app-server`.
  - Proof (log): its numbers equal what Codex itself shows at the same minute. With `CODEX_HOME` set to an empty folder it says it is logged out. The owner is never logged out. A packaged build with an empty configuration lists the extension, and it can be switched off and on.
- [ ] `M3-46` It reads Claude's limits.
  - Proof (log): its numbers equal what Claude Code itself shows at the same minute. With `CLAUDE_CONFIG_DIR` set to an empty folder it says it is logged out. If Claude still finds the login there, use a test account.
- [ ] `M3-47` The AI limits card: one ring per limit, reset times, `⌘1` to `⌘9`.
  - Proof (shot): recorded answers at 0, 79, 80 and 100%, and one that failed to refresh. Video: `⌘1` opens the provider's site.
- [ ] `M3-48` Limits in the island: compact only above `limit_warning` or after a reset.
  - Proof (test): recorded answers at 79, 80 and 81%, and a reset. Shot: the compact warning.
- [ ] `M3-49` Search the Web through Claude or ChatGPT, once bip has read that provider's limits.
  - Proof (video): Claude opens a new chat with harmless text filled in and not sent. The log records what ChatGPT's link does, and the design says so. Before that, neither can be chosen.
- [ ] `M3-50` The Amp extension, which also ships inside the app: threads that work, and threads that finished, which stay for 5 seconds.
  - Proof (video): a real Amp thread starts, finishes and shows in the island, and a click opens it. Test: a recorded stream with fields missing does not break it, and a thread that is idle at launch does not count as finished.
- [ ] `M3-51` Amp threads that wait for approval, through Amp's API with a token in the keychain.
  - Proof (video): a thread that needs approval stays in the island until it is answered. The log gives the delay.
- [ ] `M3-52` A sound when an agent finishes or needs you, once each, and in no other case.
  - Proof (video with system sound): both cases, also in full screen. Control: silent with `agents = false`.

### M3 is done

- [ ] `M3-53` The milestone's own test on the installed app.
  - Proof (video, owner): the owner edits a card and it changes on save, then an Amp thread finishes in the island. Number: the budgets from `M1-70` again, with three cards and the island on.

## M4: keep awake, cleaning, mixer, switcher

Done when Vorssaint and FinderTab are quit for good. Quit Vorssaint before testing keep awake, the mixer or the island, and FinderTab before testing ⌘Tab.

### Keep-awake sessions

- [ ] `M4-01` A session: a length, a clock time or no end, held by one system assertion.
  - Proof (log): `pmset -g assertions` lists bip's assertion during a 1-minute session and not after it, and a second one for the display only with `display_may_sleep = false`. Test: the end is right across a clock change.
- [ ] `M4-02` Start, stop and extend from the palette, a hotkey and `bip keep-awake 2h`.
  - Proof (video): `keep awake 2h` typed in the palette, extended by 30 minutes and stopped, then the same from the command. The assertion follows each time.
- [ ] `M4-03` The end is checked on wake and unlock. A manual session resumes after a restart.
  - Proof (log, owner): the owner wakes and unlocks the Mac after a session ran out, and it is over. After `kill -9` a timed session comes back with the right time left.
- [ ] `M4-04` The display may sleep, and a warning where macOS never lets it.
  - Proof (video, owner): the owner sets both display timers to one minute and quits every app that keeps the Mac awake. The display turns off during a session while a background loop keeps writing for 10 minutes. Control: without the session the loop has a gap. Shot: the warning names the power source set to Never, its button opens Lock Screen settings, and it is gone when both have a time.
- [ ] `M4-05` The battery limit.
  - Proof (test): both sides of 20%, on battery and on power. Log (owner): the charger is unplugged with the limit set above the current level, and the session ends.
- [ ] `M4-06` Sessions that start with the charger, an external display or a chosen app. Any or all.
  - Proof (video, owner): the charger is plugged in and pulled, and the assertion appears and goes. The same for a display and for an app. When all are required, one of them alone starts nothing.
- [ ] `M4-07` The rules around them: stopping by hand holds until the conditions clear, also over a restart. A manual session hands over. None starts below the battery limit.
  - Proof (test): one case per rule with a fixed clock and fake power, each failing when its rule is removed.
- [ ] `M4-08` A delay after unplugging, pause while locked, and a session when bip opens.
  - Proof (log, owner): the assertion's times against lock, unlock and unplug events.
- [ ] `M4-09` Move the pointer slightly every few minutes.
  - Proof (video): the pointer moves one point and returns, and the system's idle time resets. A moving hand is not disturbed. Without Accessibility the switch refuses and says why.
- [ ] `M4-10` Notifications when a session ends by its timer or the battery, and none when you stop it.
  - Proof (video, owner): both notifications, then a stop by hand with none.
- [ ] `M4-11` The keep-awake settings page.
  - Proof (video): every control in the design's keep-awake table changed once in the window, with `git diff` after.

### Closed lid

These tasks change whether this Mac can sleep, and nothing before `M4-14` switches sleep off for real. Before each live test, Vorssaint has quit, `pmset -g` shows `SleepDisabled 0`, and a separate timed command stands ready to run `sudo -n pmset disablesleep 0`. Each log ends with `pmset -g` showing `SleepDisabled 0`.

- [ ] `M4-12` The one administrator prompt, and a rule for exactly two commands. It appears only when you turn the switch on or start a session yourself.
  - Proof (log): in the test VM, which has no such rule yet, `sudo -n -ll` before and after differs by one entry with exactly the two commands. `visudo -c -f` accepts the file, and after `sudo -k`, `sudo -n pmset -g` is refused. After Cancel, the switch is off and the list is unchanged. A fresh start on power shows no prompt.
- [ ] `M4-17` Heat ends a closed-lid session, and a notification says why.
  - Proof (test): fake readings at each of the four steps, with the lid open and shut and with `stop_when_hot = false`. Shot: the notification. The pull request says whether a real "serious" reading was ever seen.
- [ ] `M4-13` Closed-lid mode follows the session, with a marker written before sleep is switched off.
  - Proof (test): with a stand-in for `pmset`, the marker is written before sleep goes off and removed only after it is back on. A launch that finds the marker restores sleep and keeps the mode off, even with `lid_closed = true`.
- [ ] `M4-14` The guard restores sleep when bip dies. This is the first task that switches sleep off for real.
  - Proof (log, owner): `pmset -g` shows sleep off during a session and on after it. With bip started by launchd and its restart held back, `kill -9` switches sleep back on within 2 seconds, and the log names the guard's process id. With both killed, the next launch does it. Control: with the guard missing, in the stand-in from `M4-13`, sleep stays off.
- [ ] `M4-15` A lid that is already shut when the session ends puts the Mac to sleep.
  - Proof (log, owner): the owner closes the lid during a session that ends after 2 minutes, then again with bip killed. `pmset -g log` shows the sleep after each. With an external display on power, the Mac stays awake.
- [ ] `M4-16a` The built-in display is off while the lid is closed, and back when it opens.
  - Proof (log, owner): display state and brightness are sampled every second across a lid close, with and without an external display. A display that wakes behind the closed lid goes off again. After opening, the brightness is the old one, also after a crash.
- [ ] `M4-16b` With the lid open, `display_may_sleep` still works while sleep is switched off.
  - Proof (log, owner): with the display timer at one minute, the display turns off, and the log says whether macOS or bip did it.
- [ ] `M4-18` A real job with the lid closed.
  - Proof (log, owner): with no external display, a loop writes the time every 10 seconds for 30 minutes with the lid shut, with no gap over 15 seconds. Control: the same without the mode has a gap.

### Keep awake, seen

- [ ] `M4-19` The keep-awake card: one switch with the time left.
  - Proof (video): on and off by Enter and by click. Shot: off, timed, without end, light and dark.
- [ ] `M4-20` The session in the island, marked when the lid may close. It can be started there too.
  - Proof (shot): with and without the mark. Video: a session starts from the island and the time counts down.
- [ ] `M4-21` The menu bar icon with the time left, only while something is on, with Settings, Restart to Update and Quit.
  - Proof (video): it appears with a session and goes with it. Every menu item works, and Restart to Update shows only when an update is ready.
- [ ] `M4-22` `power` in the extension API.
  - Proof (log): an extension holds a session, and disabling the extension releases the assertion.

### Cleaning mode

Until `M4-26` is merged, every build unlocks itself after 30 seconds.

- [ ] `M4-23` The lock: keys, modifiers, scrolling, gestures and media keys are dropped on a kernel thread. It refuses to start without full Accessibility or under Secure Input.
  - Proof (video, owner): the owner types, scrolls, swipes and presses the media and brightness keys before, during and after the lock. A focused TextEdit document, the page, the volume and the brightness change only before and after. It also holds across a UI reload. Both refusals are shown.
- [ ] `M4-24` Five Escapes, each within six seconds of the last.
  - Proof (test): 5.9 and 6.1 seconds, another key in between, a held Escape, a modifier. Video: the five dots fill and the lock ends.
- [ ] `M4-25` The black overlay on every display, Space and full-screen app, the Unlock button, and the option that keeps the screen visible.
  - Proof (video): two displays, with one app in full screen, unlocked by a click. Shot: the small panel.
- [ ] `M4-26` The lock fails open, and the 30-second unlock is gone.
  - Proof (log, owner): a separate process will kill bip after 60 seconds. The lock still holds at 40 seconds. In separate runs it ends within 2 seconds of its cause: five Escapes with the UI thread stopped, Accessibility taken away, the user switched, bip killed. When macOS disables the tap, the lock comes back or ends.
- [ ] `M4-27` What still gets through: the power button and Touch ID.
  - Proof (video from a phone, owner): the owner presses each during the lock. The design says what happened.

### Volume mixer

- [ ] `M4-28` The list of apps that play or hold a connection, with helpers under their app.
  - Proof (log): a browser playing in a helper process is one row. The list matches the system's own audio clients.
- [ ] `M4-32` The System Audio Recording permission is confirmed before the first tap.
  - Proof (test): while the permission is denied or unknown, no tap is created.
- [ ] `M4-31` Apps that are never tapped, and Discord and Teams, which need your yes.
  - Proof (test): each listed app against its rule.
- [ ] `M4-29a` From slider to gain, and the limiter.
  - Proof (test): 50% is −12 dB and 200% is +12 dB. A loud tone at 200% stays under the limiter's ceiling with no clipped sample, and a quiet one passes unchanged.
- [ ] `M4-29b` One app's volume from 0 to 200%, set through the kernel.
  - Proof (number): the measurement from `S5-1`, with a second app unchanged.
- [ ] `M4-30` When a tap exists: only after the volume changed, kept until the app goes quiet, gone when the app quits, and never a muted app left behind.
  - Proof (log, owner): bip's own list of taps at each step, matched with what a recording hears. The sound continues across a UI reload. After `kill -9` of bip the app is audible at full level. Two failed attempts leave the app alone. On a headset, no microphone runs.
- [ ] `M4-33` Outputs with more than two channels, and changes of device or sample rate.
  - Proof (number, owner): on an output that reports more than two channels, the level matches the direct level within 1 dB. Log: the taps are rebuilt after headphones connect and after a rate change, and the sound continues.
- [ ] `M4-35` The mixer view: sliders, mute, the mark for apps playing now, master volume and output picker.
  - Proof (video, owner): each control by keyboard and pointer, with the system's own volume and output read after. Without the permission it shows master volume and the picker only. Discord or Teams ask first. The menu bar icon shows while one app's volume is changed.
- [ ] `M4-34` Bluetooth outputs, as the owner decided after spike 5.
  - Proof (video, owner): on Bluetooth the sliders work, or stay at 100% and say why.
- [ ] `M4-36` The mixer as a card and in the island.
  - Proof (video): a slider moved in the island moves in the palette.
- [ ] `M4-38` `audio` in the extension API.
  - Proof (log): an extension reads and sets one app's volume, and the mixer shows it.

### Now playing and headphones

- [ ] `M4-46` What plays, read through macOS's private service.
  - Proof (log): title, artist and state from Music and from a browser, against what those apps show. If the call is missing, the feature is off and says so.
- [ ] `M4-37` Pause when headphones disconnect.
  - Proof (video with sound, owner): the owner disconnects while Music plays. It pauses and the speakers' volume returns. With an app that ignores the pause, the speakers stay muted and Unmute works. An app that was paused before does not start. After `kill -9` with the speakers muted, the next launch offers to put them back and does not unmute on its own.
- [ ] `M4-47` The now-playing card.
  - Proof (video): play, pause, next and previous on Music. A click elsewhere on the card opens the app.
- [ ] `M4-48` Now playing in the island, leading while Music or Spotify is in front.
  - Proof (video): a track change shows, and the controls work.

### App switcher

The switcher is for the Mac only.

- [ ] `M4-39` The list of apps with windows, including minimized, hidden and other-Space windows, by most recent use.
  - Proof (log): five test apps, one per state and one with no window. The list has the four with windows in the right order.
- [ ] `M4-41` The panel and its keys: Tab, ⇧Tab, arrows, Return, releasing ⌘, Escape, H, Q and a click.
  - Proof (video): opened by a test command, each key, with the front app logged after it.
- [ ] `M4-40` ⌘Tab is bip's while the switcher is on and bip runs, by the route spike 4 chose. In every other case it is macOS's.
  - Proof (video, owner): one take with ⌘Tab after each of these: switcher on, switched off, on again, bip quit, bip started, `kill -9`. The first press after each is already right, and a quick ⌘Tab goes to the last app. If spike 4 chose the private call, the next launch also gives ⌘Tab back after bip and the guard were both killed. The owner repeats it on the real keyboard.
- [ ] `M4-42` Pictures of each app's windows. A click on one goes to that window.
  - Proof (video): an app with three windows, one minimized and one on another Space, each picked by its picture. Number: ⌘Tab to panel, with 20 windows open.
- [ ] `M4-43` `window_pictures` and `hide_apps_without_windows` in every combination.
  - Proof (video): all six. Log: with pictures off and `none`, bip has no event tap.
- [ ] `M4-44` Secure Input, and missing Screen Recording or Accessibility permission.
  - Proof (video, owner): in an empty password field, ⌘Tab opens macOS's switcher. Without Screen Recording, bip's shows icons and titles. Without Accessibility for the entire Mac, the switcher refuses to start, says which choice to make, and ⌘Tab is macOS's.
- [ ] `M4-45` `windows` in the extension API.
  - Proof (log): an extension lists the test windows and focuses one.

### File shelf

- [ ] `M4-49` Drop files on the notch. They stay until removed, as references.
  - Proof (video): two files dropped, still there after a restart. Log: a 5 GB sparse file adds no more to bip's data folder than a small one. A deleted file says so.
- [ ] `M4-50` A right click offers the actions of a file row.
  - Proof (video): copy and show in Finder.
- [ ] `M4-51` Drag a file out of the shelf into another app.
  - Proof (video): dragged into a Finder folder and into a mail draft.

### Volume and brightness

- [ ] `M4-52` The volume keys change the volume and show it in the island, in place of macOS's display.
  - Proof (video): bip's display shows and macOS's does not, with the system's volume read after each press. ⇧⌥ steps still work.
- [ ] `M4-53` The same for brightness.
  - Proof (video): the same, with the display's brightness read after each press.
- [ ] `M4-54` Without Accessibility, or with the switch off, macOS does both itself.
  - Proof (video, owner): the keys work and macOS's display shows. Log: bip has no event tap for them.

### Everything together

- [ ] `M4-55` A feature that is switched off runs nothing, and no permission is asked for at launch. A missing private call takes down its own feature only.
  - Proof (log): every feature off, then on, one at a time, with bip's event taps, assertions, audio taps and child processes listed, and its keys pressed. Test: each private call is missing in turn, and only what the design says degrades. Video (owner): a new bundle id launches on the charger with no prompt.
- [ ] `M4-56` Updates also wait for an open lid, no cleaning lock and no app playing at a changed volume. A session with its lid setting and changed volumes carry over the restart.
  - Proof (test): each condition alone. Log: a real update during a closed-lid session with one quiet app at 50%. After it the session has the right time left, a new guard runs, and the app plays at 50%.
- [ ] `M4-57` The budgets again, with everything on.
  - Proof (number): the `M1-70` and `M2-11` measurements on the release build.
- [ ] `M4-58` Vorssaint and FinderTab are quit for good.
  - Proof (video, owner): one take through a session, cleaning mode, the mixer, ⌘Tab, the shelf and the volume keys with both apps gone from the process list. Then one working day of the owner's own use, with restarts and errors from bip's log.

## M5: Windows

Done when the features of M1 to M4, without the app switcher, pass on Windows 11. The design's Windows parts come from reading, so `M5-01` reviews them first. The tasks below are coarser than the ones above, and that review splits them. "As `M1-22`" means that task's proof, repeated on Windows.

### Start

- [ ] `M5-01` Review the Windows design and get a Windows 11 laptop an agent can drive. Give every feature that applies to Windows a task here, with a proof that uses Windows' own tools. Decide what the design leaves open: code signing, script commands, restart after a crash, the heat stop, the display behind a closed lid, and volume and brightness in the island.
  - Proof (log, owner): each decision written into the design with the owner's answer. Shot: a remote session on the laptop with `nsh --version` at the pinned release.
- [ ] `M5-02` A throwaway palette: focus return, Acrylic and `RegisterHotKey`.
  - Proof (video): type in Notepad, press the key, type in the palette, Esc, keep typing in Notepad without a click. Shot: Acrylic over a colorful window.
- [ ] `M5-03` The Windows package with the `bip` command in it.
  - Proof (log): a clean Windows user account installs it, `bip` answers in a terminal, and the signature is what `M5-01` decided.

### Launcher and clipboard

- [ ] `M5-04` Named pipe, configuration in `%APPDATA%\bip` and data in `%LOCALAPPDATA%\bip`.
  - Proof (log): as `M1-06`, `M1-12` and `M1-13`. The pipe's access list names your account only.
- [ ] `M5-07` Global hotkeys, and a toast for one that another app holds.
  - Proof (video): as `M1-37` and `M1-41`, with a test command.
- [ ] `M5-05a` The palette and its actions on demo rows: placement, closing, focus return, and ⌘ shown and used as Ctrl.
  - Proof (video): as `M1-20`, `M1-21` and `M1-24b`, with the front window logged.
- [ ] `M5-06` Materials: Acrylic, nearly opaque popovers, an opaque fallback.
  - Proof (shot): as `M1-17`, and the ⌘K panel over moving content with no ghost of an earlier frame.
- [ ] `M5-08` Classic and packaged apps from the Apps folder, and an app's key.
  - Proof (video): as `M1-38`, with one app of each kind. Log: the count equals the Apps folder's.
- [ ] `M5-09` Script commands, in the form `M5-01` decided.
  - Proof (video): as `M1-43`, `M1-44` and `M1-45`.
- [ ] `M5-10` Clipboard capture, and copies that ask not to be kept.
  - Proof (log): as `M1-48` and `M1-50`, with `ExcludeClipboardContentFromMonitorProcessing`.
- [ ] `M5-11` Paste into the previous window.
  - Proof (video): as `M1-54` in Word. In an elevated window the entry stays on the clipboard and bip says so.
- [ ] `M5-12` Start at login and restart after a crash, as `M5-01` decided.
  - Proof (log): as `M1-63` and `M1-65`.
- [ ] `M5-05b` The settings window and first run.
  - Proof (video): as `M1-66` and `M1-68`.
- [ ] `M5-13` Settings pages and system actions.
  - Proof (video): as `M2-26` and `M2-27b`, and as `M2-28` in a virtual machine.
- [ ] `M5-14` File search.
  - Proof (number): as `M2-04` and `M2-11` on that laptop.
- [ ] `M5-15a` Calculator in the region's format.
  - Proof (video): as `M2-14`.
- [ ] `M5-15b` Quicklinks, site shortcuts and web search.
  - Proof (video): as `M2-32`, `M2-34` and `M2-35`.
- [ ] `M5-15c` Emoji.
  - Proof (video): as `M2-36b` and `M2-37`.
- [ ] `M5-15d` `bip://` links and their question.
  - Proof (video): as `M2-38` and `M2-39`.

### Extensions and island

- [ ] `M5-17a` The extension host, with secrets in Windows' credential store.
  - Proof (video): as `M3-05`, `M3-07` and `M3-14b`, with an unchanged extension folder from macOS.
- [ ] `M5-19` The island as a black pill, gone in full screen and while empty.
  - Proof (video): as `M3-36`, `M3-31`, `M3-32` and `M3-33`.
- [ ] `M5-17b` Cards, and one card in both the launcher and the island.
  - Proof (video): as `M3-26` and `M3-14c`. Shot: as `M3-25`.
- [ ] `M5-18` AI Usage and Amp.
  - Proof (video): as `M3-47`, `M3-48` and `M3-50`.
- [ ] `M5-20` Dev servers and `bip island push`.
  - Proof (video): as `M3-37`, `M3-43` and `M3-44`.
- [ ] `M5-21` The file shelf.
  - Proof (video): as `M4-49`, `M4-50` and `M4-51`.

### System tools

- [ ] `M5-22a` Keep-awake sessions, the battery limit, and the tray icon with the time left.
  - Proof (log, owner): as `M4-01`, `M4-05` and `M4-21`, with `powercfg /requests`. On battery with Modern Standby, the log shows when Windows ends the request, and bip says so.
- [ ] `M5-22b` Automatic sessions and their rules.
  - Proof (log, owner): as `M4-06`, `M4-07` and `M4-08`.
- [ ] `M5-23` Closed lid through the power plan, restored after a crash.
  - Proof (log, owner): as `M4-14` and `M4-18`. The power plan is identical before and after. The design says whether changing it needs administrator rights.
- [ ] `M5-24` Cleaning mode with a keyboard hook.
  - Proof (video, owner): as `M4-23`, `M4-24`, `M4-25` and `M4-26`. Ctrl+Alt+Del still works.
- [ ] `M5-25` The mixer, 0 to 100%.
  - Proof (video): one app's level changes in Windows' own mixer as the slider moves, and the tray icon shows while it is changed.
- [ ] `M5-26` Now playing, and pause when headphones disconnect.
  - Proof (video, owner): as `M4-37` and `M4-47`.

### M5 is done

- [ ] `M5-16` Updates.
  - Proof (log): as `M2-42`, `M2-43` and `M4-56`.
- [ ] `M5-28` The budgets and one take through every feature.
  - Proof (number): `M1-70` and `M2-11` on the laptop. Video (owner): each row of the design's feature table that applies to Windows once, with gaps named.

## M6: Linux

Done when the palette, the island and cleaning mode work on Omarchy and plain Hyprland, then on KDE, Sway, niri and COSMIC. The app switcher is not part of it. The tasks below are as coarse as M5's, and `M6-01` splits them when it reviews the Linux design. "As `M1-22`" means that task's proof, repeated on Linux.

### The daemon and its front end

- [ ] `M6-01` Review the Linux design against what spike 6 found and against the current Hyprland, Quickshell and Omarchy. Give every feature that applies to Linux a task here. Decide what the design leaves open: restart of the daemon after a crash, the heat stop, the display behind a closed lid, and which display the palette uses outside Hyprland.
  - Proof (log, owner): each changed version with what it changes, each decision with the owner's answer, and the design corrected.
- [ ] `M6-02` `bip daemon`: the kernel and the socket with no window.
  - Proof (log): the shared cases from `M1-07` pass over the socket. `ldd` lists no GTK.
- [ ] `M6-03` `Bip.qml`, the one socket client: calls, subscriptions, reconnect, and refusal of another protocol version.
  - Proof (video): the daemon is killed and started again, and an open test window recovers with each subscription made once.
- [ ] `M6-04` The daemon starts Quickshell and starts it again when it exits.
  - Proof (log): `kill -9` of Quickshell gives a new process id, and the socket keeps answering while it is gone.
- [ ] `M6-05` The Rust client plugin. Skip this task unless spike 6 asked for it.
  - Proof (number): the measurement from `S6-2` with and without it. Log: it survives a reload on save, and the pull request says what its license and packaging need.
- [ ] `M6-06` The theme over the socket, and the controls in QML.
  - Proof (shot): the control sheet from `M1-18` beside its macOS version. Video: a change in `theme.toml` recolors an open window.

### Launcher and clipboard

- [ ] `M6-11` Apps from `.desktop` files, with Flatpak.
  - Proof (log): the list matches the files in the XDG folders, without hidden entries. One app of each kind opens through a call over the socket.
- [ ] `M6-07` The palette and its list on layer-shell, on the focused display.
  - Proof (video): opened over the socket, as `M1-20`, `M1-22`, `M1-21` and `M1-23`, with `hyprctl activewindow` before and after. Shot: blur, or the opaque look without it.
- [ ] `M6-08` The ⌘K panel, from the same actions the kernel sends on macOS.
  - Proof (video): as `M1-24b`.
- [ ] `M6-10` Hotkeys through `GlobalShortcut`, taking a key from Omarchy only when `[hotkeys]` names it.
  - Proof (video): with the Lua file loaded by hand, as `M1-37` and `M1-38`. Changing what `alt+1` runs leaves the Lua file untouched, a key taken out of the table goes back to Omarchy, and Omarchy's other keys still work.
- [ ] `M6-09` `bip hyprland install`: the Lua file, the one line to add, and the start with the session.
  - Proof (video): from a fresh Omarchy, the command, the line, a new login, and the palette opens. Log: with the Lua file missing, Hyprland starts without an error.
- [ ] `M6-12` Script commands and their three modes.
  - Proof (video): as `M1-43`, `M1-44` and `M1-45`.
- [ ] `M6-13` Clipboard capture through data-control, and password managers' copies left out.
  - Proof (log): as `M1-48` and `M1-50`, with `x-kde-passwordManagerHint`. A copy made while Quickshell is gone is in the history.
- [ ] `M6-14` The history view and paste through Hyprland's dispatcher, with Ctrl+Shift+V in terminals.
  - Proof (video): as `M1-52b` and `M1-54`, into a text editor and into a terminal, with the opening key still held.
- [ ] `M6-15` File search within the system's watch limit.
  - Proof (log): as `M2-04`. With the limit set below the folder count, bip says it rescans instead, and a new file is found after the next scan.
- [ ] `M6-16` Omarchy's menu entries as rows, and system actions.
  - Proof (log): the row count equals the entries in both menu files. Video: five of them run, and a changed overlay file updates the list.
- [ ] `M6-17a` Calculator in QML.
  - Proof (video): as `M2-14`.
- [ ] `M6-17b` Quicklinks, site shortcuts and web search in QML.
  - Proof (video): as `M2-32`, `M2-34` and `M2-35`.
- [ ] `M6-17c` Emoji in QML.
  - Proof (video): as `M2-36b` and `M2-37`.
- [ ] `M6-17d` `bip://` links and their question in QML.
  - Proof (video): as `M2-38` and `M2-39`.
- [ ] `M6-18` The settings window and first run in QML.
  - Proof (video): as `M1-66` and `M1-68`.
- [ ] `M6-19` `theme = "omarchy"`.
  - Proof (video): switching Omarchy's theme recolors the open palette.

### Extensions and island

- [ ] `M6-20a` Extensions in QML through the `qml` key: commands and widgets. Bip says that they run with your full rights.
  - Proof (video): a command opens its view, and a card reloads on save.
- [ ] `M6-21` The island as a black pill, with activities, modules and `bip island push`.
  - Proof (video): as `M3-36`, `M3-31`, `M3-32`, `M3-33`, `M3-37` and `M3-40`.
- [ ] `M6-20b` Background tasks in QML.
  - Proof (log): as `M3-19`.
- [ ] `M6-22` AI Usage from Omarchy's own records, and Amp threads.
  - Proof (log): the numbers equal Omarchy's Agents panel, and bip starts no collector. Video: an Amp thread finishes in the island.
- [ ] `M6-23` Dev servers.
  - Proof (video): as `M3-43` and `M3-44`.
- [ ] `M6-24` The file shelf.
  - Proof (video): as `M4-49`, `M4-50` and `M4-51`.

### System tools

- [ ] `M6-25a` Keep-awake sessions through logind and the ScreenSaver service, the battery limit, and the tray icon.
  - Proof (log): `systemd-inhibit --list` shows the lock during a session. Omarchy's screensaver and lock stay away past their times, and return after it. As `M4-05` and `M4-21`.
- [ ] `M6-25b` Automatic sessions and their rules.
  - Proof (log, owner): as `M4-06`, `M4-07` and `M4-08`.
- [ ] `M6-26` Closed lid through a logind lid lock.
  - Proof (log, owner): as `M4-18` on a laptop. The session still locks.
- [ ] `M6-27` Cleaning mode on layer-shell.
  - Proof (video, owner): as `M4-23`, `M4-24`, `M4-25` and `M4-26`. The design says which compositor keys and media keys still get through.
- [ ] `M6-28` The mixer over the PulseAudio protocol.
  - Proof (log): `pactl list sink-inputs` follows one app's slider, also above 100%, and the tray icon shows while it is changed.
- [ ] `M6-29` Now playing, and pause when headphones disconnect, through MPRIS.
  - Proof (video, owner): as `M4-37` and `M4-47`.

### Everywhere else

- [ ] `M6-31` The release archive, and a package that depends on `quickshell`.
  - Proof (log): a fresh Omarchy goes from the package to a working palette with only the documented steps.
- [ ] `M6-32` Plain Hyprland without Omarchy.
  - Proof (video): palette, hotkeys, clipboard, island and cleaning mode in one take.
- [ ] `M6-33` KDE Plasma, with hotkeys through the portal.
  - Proof (video): the same take. The design says what the portal asks and what is missing.
- [ ] `M6-34` Sway.
  - Proof (video): the same take, with keys bound to `bip run` in Sway's configuration.
- [ ] `M6-35` niri.
  - Proof (video): the same take, with keys bound to `bip run` in niri's configuration.
- [ ] `M6-36` COSMIC.
  - Proof (video): the same take. The design says how keys are bound there.

### M6 is done

- [ ] `M6-37` The budgets and one take through every feature on Omarchy.
  - Proof (number): `M1-70` and `M2-11` on real hardware. Video (owner): each row of the design's feature table that applies to Linux once, with gaps named.

## Not in this list

Snippets, window management, menu bar search, window switching by search, and modifier-only keys come after M4 and have no design yet. They get tasks when they get one.
