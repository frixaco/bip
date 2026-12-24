# Mac prototype extensions

Open **Bip Settings** → **Widgets** and turn on **Tally**. From the first suggestion press ↑, move right to Tally, and press Return. Search for **Open Tally**. Its counter is shared by copies of the view and survives **Reload**, but not a restart. Enable and disable are session controls too.

To make an editable copy, run these commands from the repository root with the packaged app running:

```sh
bip="out/Bip Prototype.app/Contents/Helpers/bip"
"$bip" ext new my-tally
"$bip" ext reload my-tally
```

The new folder is `~/.config/bip-prototype/extensions/my-tally/` (or `$BIP_CONFIG_DIR/extensions/my-tally/`). Its editor configuration points at the API types inside the app. `tally` itself is reserved. Open **Open my-tally** in the launcher and save the TSX while it is open: Bip checks the entry and its imports every 400 ms. Syntax errors leave the previous view running. Reload replaces the engine, resetting local signals. After changing the manifest, use **Manage Extensions** → **Refresh** or `ext reload`.

Use API `"1"` and a separate entry file for each surface or task. A `mode = "view"` command or a widget calls `mount` in a `.tsx` file, as in [Tally](tally/Tally.tsx). A `[[widget]]` entry declares its surfaces in [the manifest](tally/extension.toml). [The card](tally/Card.tsx) uses `bip.onPress` for the keyboard and `bip.state` to share its value.

## Share code between entries

User extensions can statically import [@bip/api](../packages/api/index.ts), relative modules and ES modules installed in the extension's own `node_modules`. For example, install `pretty-bytes` with `npm install --ignore-scripts pretty-bytes@6.1.1` inside the extension. A shared `format.ts` can export a formatter for a widget and a search provider:

```ts
import prettyBytes from "pretty-bytes";
export const format = (bytes: number) => prettyBytes(bytes, { binary: true });
```

Bip never installs packages. It compiles `.ts`, `.tsx`, `.js`, `.jsx` and `.mjs` in memory, up to 128 files and 4 MiB per entry, with a 256 KiB limit per file. Imports and symlinks cannot lead outside the extension. Use ES modules without Node built-ins, CommonJS or dynamic imports. Packages share the extension's permissions. Bip refuses `[access]` until there is a consent flow.

## Actions, search and background tasks

These entries run without a window. Append the blocks you need to `extension.toml`:

```toml
[[command]]
id = "reset"
title = "Reset counter"
mode = "action"
entry = "Reset.ts"

[search]
entry = "Search.ts"

[[background]]
entry = "Poll.ts"
every = "3m"
```

Import `bip` from `@bip/api` in each `.ts` file. Register one callback per file:

- In `Reset.ts`, `bip.action(async () => { await bip.state<number>("count", 0).set(0); return "Reset"; })` updates all copies. Returning a short string shows it briefly after the launcher closes.
- In `Search.ts`, `bip.search(q => q === "dozen" ? [{ id: "dozen", title: "One dozen", value: "12" }] : [])` adds a suggestion. Return inserts its value into the field. Bip accepts up to ten rows with distinct IDs and discards replies to old queries.
- In `Poll.ts`, `bip.action(async () => { await bip.storage.set("last", Date.now()); })` records each run. Use whole seconds, minutes or hours from `1s` through `24h`. A timer skips a tick if the previous call is still running.

Use `bip.storage.get`, `set` and `remove` for persistent JSON, never secrets. Each extension gets up to 64 keys of 64 KiB each. `bip.apps.list()` returns names, bundle IDs and running status, and `bip.apps.frontmost()` returns a bundle ID or `null`. `bip.island.push({ id: "build", title: "Building", progress: 0.4 })` updates an activity owned by this extension. `bip.island.end("build", "Built")` shows the result briefly. Enable the island in Settings to see it.

Use `await bip.power.hold()` during a job and `await bip.power.release()` in `finally`. Each extension has one shared hold, even across multiple views. Disabling the extension releases it. An extension alone cannot move the pointer or keep a closed Mac awake.

NSH 0.10.1's macOS `AppView` has no per-view Rust module filter. Its `load` synchronously copies process-wide UI sets, which otherwise include `bip-native` even with an explicit capability policy. [The native component](../ext/bip-native/src/extensions/surface.rs) limits that snapshot to `nsh/base` on the main thread, restores the two shell sets, and skips registration of nested extension surfaces. Revisit the restore list if the shell adds another Rust UI set. This is in-process isolation, not protection against a native crash.
