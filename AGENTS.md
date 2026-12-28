# Bip

## Sources of truth

- `docs/DESIGN.md` decides what bip does. Read the section for the feature you are changing before you write code. When a spike or a decision proves it wrong, fix that section in the same commit, and remove the point from "What is not verified" once a run has settled it.
- `TODO.md` tracks the UI-first roadmap, open gaps, and verified baseline. Tick a task box only when its behavior is implemented and verified (automated tests or live hardware/VM proof where headless tests cannot cover it).
- When the design changes a feature, a platform or a milestone, update `README.md` in the same commit.
- `docs/reference/` records how Tinycast, Vorssaint and Raycast behave. Use it for where windows sit, which keys do what, and edge cases. `docs/DESIGN.md` wins where they differ. Bip has its own visual design, so do not copy their look.
- "Decisions you made" in `docs/DESIGN.md` holds the owner's choices. Ask before you change one.

## License

- Bip is MIT. Tinycast is AGPL and Vorssaint is GPL, so write features from `docs/DESIGN.md`, `docs/reference/` and public API documentation, without reading either project's source in the same task. Copy none of their code or data tables, including into `docs/reference/`.
- When the reference notes do not answer a question, add the missing behavior to them, in your own words, as a separate task before you write the feature.
- Code from Nex, fff or fend may be adapted with its MIT notice.

## Boundaries

- `crates/bip-core` has no NSH dependency. NSH types stay in `ext/bip-native`, and OS calls stay in `crates/bip-platform` behind its traits.
- `crates/bip-calc` reads neither the clock nor the network. Its caller passes in the time, the time zone, the rate table, the region's currency and the number format.
- The kernel has one API with two transports, the NSH bridge and the socket. Design every new call so it also works over the socket, because the Linux UI has nothing else.
- Anything that must survive a UI reload lives in the kernel: hotkeys, clipboard capture, keep-awake sessions, the cleaning-mode lock and audio taps.
- Views never branch on the OS. Extensions in `extensions/` import only `@bip/api`.
- Apart from spike 6, write no Linux code before M6.
- NSH is pinned to v0.11.0, its latest stable release. Do not build against `main` or a nightly, and ask before moving the pin. Its API changes between releases and `main` already differs, so read NSH at the pinned tag.
- Before you write TSX or an NSH module, read NSH's own guide for agents, `skills/nsh/references/` in `longbridge/nsh`. Nex, `huacnlee/nex`, is the worked example whose layout bip follows.
- A spike is a throwaway program in `spikes/<number>-<name>/` that bip's own code never imports. Tick its box in the plan when it ends.

## Testing on this Mac

The owner works on this Mac every day and uses Tinycast, Vorssaint and FinderTab on it.

- Tinycast holds ⌘Space, ⇧⌘C, ⌥1 and ⌥2, which are the owner's own bindings. Give a development build other keys. To test those four, quit Tinycast first and start it again afterwards.
- Quit FinderTab before a test takes ⌘Tab, and Vorssaint before a test of keep awake, the notch or per-app volume, because they change the same system state. Start them again afterwards.
- These outlive a crashed test: `pmset disablesleep 1`, the system ⌘Tab shortcut switched off by the private call, a built-in display at zero brightness, muted speakers, and a registered launchd agent, which starts the test program again at every login. Before a test changes one of them, or any other system setting, write down its current value and prepare the command that restores it. Restore and check it afterwards, also when the test failed.
- Run a test that restarts, shuts down, logs out, empties the Trash, quits all apps or installs a sudoers rule in the macOS test VM, never on this Mac.
- Test a permission with a signed, packaged build opened with `open`. A program started from a terminal can borrow the terminal's permissions.
- Quit Tinycast before a test copies anything, because its clipboard history keeps every copy.
- Ask the owner before anything that shows an administrator prompt, such as installing the sudoers rule.
- The repository is public, and spikes run on the owner's real home folder, clipboard and app list. Commit no output that holds file names, clipboard contents, screenshots or tokens. Report numbers, not listings.
- Test an input lock with a timer that releases it, since the keyboard cannot stop the test.
- Development builds use their own bundle id, so they do not touch the installed app's permissions or data.
- Permissions, global hotkeys, audio and the lid cannot be tested headlessly. Say which of them you did not test.

## Commands

`scripts/nsh` fetches the pinned Apple silicon SDK (v0.11.0) into `target/`. Use it in place of a global `nsh`.

- `scripts/nsh run` opens Bip locally using an isolated dev profile (`target/dev-profile/{config,data}` unless `BIP_CONFIG_DIR`/`BIP_DATA_DIR` are set), so it never touches the installed app's data, socket, launch agent, or closed-lid guard. Its toggle shortcut is configured in `[hotkeys]` (`bip.toggle`).
- `scripts/check-boundaries` enforces the crate, styling, and OS-isolation rules above.
- `scripts/check-tests` enforces the test pyramid (`*.unit.test.ts`, `*.component.test.tsx`, `*.feature.test.tsx`), deterministic clocks, and behavioral selectors (no `testID`/`id:`, no real timers/clocks, no `waitUntil`).
- `scripts/test-diagnostics [--clock-sweep]` runs all JS/TS suites with per-tier timing budgets and optional year-end/leap-day/DST sweeps.
- `cargo test --workspace` runs the Rust tests. `scripts/nsh check` checks the bridge and TSX, and `scripts/nsh build` bundles the UI.
- `scripts/nsh test tests/palette.feature.test.tsx` runs a test suite. Add `--target macos --headless` for AppKit rendering.
- `scripts/package out` builds, adds `Contents/Helpers/bip` and the launch agent, signs (`BIP_SIGN_IDENTITY` or ad hoc), and verifies `out/Bip.app`.
- `scripts/release-patch` builds a signed NSH 0.11 `.nshpkg` OTA patch and signed `latest.json` / `latest.json.sig` (with optional zstd delta patches) for GitHub Releases.
- `scripts/local-patch` delivers **TSX / UI / styling changes** straight into an already-installed `~/Applications/Bip.app` without rebuilding Rust or resetting macOS permissions:
  - Set `[updates].feed_url = "http://127.0.0.1:4199/latest.json"` (with `mode = "ask"` or `"install"`) in `~/.config/bip/config.toml`.
  - Run `./scripts/local-patch` after TSX edits to publish a signed `.nshpkg` + zstd delta `.nshpatch` (~1s), start/reuse the loopback server on `127.0.0.1:4199`, and nudge the running `Bip.app` over its Unix socket (opening Bip also checks automatically when `feed_url` is loopback). Use `./scripts/local-patch --stop` to stop the local server.
  - Prefer `./scripts/local-patch` for TSX-only updates to the installed app; use `BIP_SIGN_IDENTITY="…" ./scripts/package out` (same Developer ID Team ID so TCC grants stay intact) whenever Rust, Swift, `nsh.json`, or native assets change.
