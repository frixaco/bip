# Bip

## Sources of truth

- `docs/DESIGN.md` decides what bip does. Read the section for the feature you are changing before you write code. When a spike or a decision proves it wrong, fix that section in the same commit, and remove the point from "What is not verified" once a run has settled it.
- `docs/reference/` records how Tinycast, Vorssaint and Raycast behave. Use it for where windows sit, which keys do what, and edge cases. `docs/DESIGN.md` wins where they differ. Bip has its own visual design, so do not copy their look.
- "Decisions you made" in `docs/DESIGN.md` holds the owner's choices. Ask before you change one.

## License

- Bip is MIT. Tinycast is AGPL and Vorssaint is GPL, so write features from `docs/DESIGN.md`, `docs/reference/` and public API documentation, without reading either project's source in the same task. Copy none of their code or data tables, including into `docs/reference/`.
- When the reference notes do not answer a question, add the missing behavior to them, in your own words, as a separate task before you write the feature.
- Code from Nex, fff or fend may be adapted with its MIT notice.

## Boundaries

- `crates/bip-core` has no NSH dependency. NSH types stay in `ext/bip-native`, and OS calls stay in `crates/bip-platform` behind its traits.
- The kernel has one API with two transports, the NSH bridge and the socket. Design every new call so it also works over the socket, because the Linux UI has nothing else.
- Anything that must survive a UI reload lives in the kernel: hotkeys, clipboard capture, keep-awake sessions, the cleaning-mode lock and audio taps.
- Views never branch on the OS. Extensions in `extensions/` import only `@bip/api`.
- Apart from spike 6, write no Linux code before M6.
- Pin the exact NSH version. Its API changes between releases, so check the pinned version's documentation instead of relying on memory.

## Testing on this Mac

The owner works on this Mac every day and uses Tinycast, Vorssaint and FinderTab on it.

- Tinycast holds ⌘Space, ⇧⌘C, ⌥1 and ⌥2. Give a development build other keys.
- Two settings outlive a crashed test: `pmset disablesleep 1`, and the system ⌘Tab shortcut switched off by the private call. Before you run code that changes one, prepare the command that undoes it, and check the state afterwards.
- Test an input lock with a timer that releases it, since the keyboard cannot stop the test.
- Development builds use their own bundle id, so they do not touch the installed app's permissions or data.
- Permissions, global hotkeys, audio and the lid cannot be tested headlessly. Say which of them you did not test.

## Commands

There is no code yet, so there are no build or test commands. Add them here with the first code that needs them.
