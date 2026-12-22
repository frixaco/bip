# Bip

Bip is a launcher and desktop utility for macOS, Windows and Linux, with extensions you write in TSX and see change as you save. It is one app in place of three: Tinycast (launcher, hotkeys, clipboard history), Vorssaint (keep awake, cleaning mode, volume mixer) and FinderTab (app switcher).

**Bip is a design so far. There is no code to build or run yet.** The next step is the six throwaway spikes in the [plan](docs/DESIGN.md#plan-six-spikes-then-six-milestones), which test the assumptions the design rests on.

## What it will do

| Milestone | What arrives |
| --- | --- |
| M1 | palette, app search, global hotkeys, script commands, clipboard history, plain-text configuration, the `bip` command |
| M2 | file search, calculator and currency, system settings and actions, quicklinks and site shortcuts, emoji |
| M3 | extensions and widgets with hot reload, dynamic island, AI usage limits, Amp threads, dev servers |
| M4 | keep awake with the lid closed, cleaning mode, per-app volume, app switcher with window pictures, now playing, file shelf |
| M5 | Windows |
| M6 | Linux, starting with Hyprland and Omarchy |

M1 to M4 are built on macOS 26 and later.

## How it is built

A Rust kernel owns everything that must not stop: hotkeys, clipboard capture, keep-awake sessions, audio, search and storage. The UI is a separate layer that can reload at any time. On macOS and Windows it is TSX on [NSH](https://nsh.dev), in the same process. On Linux it is QML on [Quickshell](https://quickshell.org), which talks to the kernel over a local socket.

All configuration lives in `~/.config/bip` as TOML, so it fits in a dotfiles repository.

## Documents

- [docs/DESIGN.md](docs/DESIGN.md): the architecture, each feature's behavior on each OS, the plan, and what is still unverified.
- [docs/reference/](docs/reference/): how [Tinycast](docs/reference/tinycast.md), [Vorssaint](docs/reference/vorssaint.md) and [Raycast](docs/reference/raycast.md) behave: where their windows sit, their keys and defaults, and how they work underneath.
- [AGENTS.md](AGENTS.md): project rules for coding agents.

## License

MIT. Tinycast is AGPL-3.0 and Vorssaint is GPL-3.0-or-later, so no code or data tables from either may enter this repository. [Decision 1](docs/DESIGN.md#decisions-you-made) explains the rule.
