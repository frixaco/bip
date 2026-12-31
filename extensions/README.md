# Bip extensions

To scaffold a new extension with editor types, run these commands with the packaged app running:

```sh
bip="out/Bip.app/Contents/Helpers/bip"
"$bip" ext new my-widget
"$bip" ext reload my-widget
```

The new folder is `~/.config/bip/extensions/my-widget/` (or `$BIP_CONFIG_DIR/extensions/my-widget/`). Its editor configuration points at the API types inside the app. Open **Open My Widget** in the launcher and save the TSX while it is open: Bip watches extension files with an event-driven `notify` watcher (~100 ms debounce, zero polling at rest) and reloads automatically on save. Syntax errors leave the previous view running. Reload replaces the engine, resetting local signals while preserving values in `bip.state`. After changing the manifest, use **Manage Extensions** → **Refresh** or `ext reload`.

Use API `"1"` and a separate entry file for each surface or task. A `mode = "view"` command or a widget calls `mount` in a `.tsx` file.

## Unified widgets & settings

A `[[widget]]` entry declares its surfaces (`"launcher"`, `"island"`) and layout hints in `extension.toml`, and `[[setting]]` declares user-configurable fields rendered inline in **Manage Extensions → Settings**:

```toml
name = "my-widget"
title = "My Widget"
version = "0.1.0"
api = "1"
# default_enabled = true # honored only for signed bundled extensions

[[widget]]
id = "card"
title = "My Card"
entry = "src/Widget.tsx"      # or optional launcher_entry / island_entry
surfaces = ["launcher", "island"]
launcher_span = 6             # 3..=12 (default 6)
island_size = "half"          # "half" | "full" (default "half")

[[setting]]
key = "refresh_mode"
title = "Refresh Mode"
type = "choice"               # bool | string | choice | secret
options = ["auto", "manual"]
default = "auto"
description = "Shown below the control in Manage Extensions → Settings."

[[setting]]
key = "api_token"
title = "API Token"
type = "secret"               # requires [access].secrets = true; stored in Keychain
placeholder = "tok_…"
```

- **Surface awareness (`bip.surface`):** Every mounted view receives synchronous `bip.surface` (`{ kind: "view" | "launcher" | "island", size: "compact" | "half" | "full" }`), so one widget component can adapt cleanly to launcher cards and Dynamic Island tiles (or split into `launcher_entry` and `island_entry`).
- **Warm island caching & blackout theme:** Island widget `AppView`s stay warm in memory across notch expand/collapse so reopening the notch renders immediately with zero QuickJS boot, and are evicted when the extension is disabled, reloaded, or removed, or when the island is switched off. Island surfaces automatically receive a forced-dark blackout theme override even in macOS Light Mode.
- **Launcher cards:** Cards use `bip.onPress` for keyboard activation, `bip.launcher.setCardActions(actions)` + `bip.launcher.onCardAction(handler)` to add contextual `⌘K` actions, and `bip.state` (JSON-serializable values up to 64 KiB per key) to share reactive state across surfaces and reloads.
- **Settings (`bip.settings`):** Read or subscribe to declared `[[setting]]` values with `bip.settings.get(key, fallback?)`, `bip.settings.list()`, `bip.settings.onChange(cb)`, and the reactive `bip.settings.values()` accessor. Secret settings are stored in the OS Keychain and read through `bip.secrets.get(key)`.
- **UI helpers:** `@bip/api` exports `<Ring>` (V5 remaining-quota circular gauge with `percent`, `size`, `strokeWidth`, `tone`, `trackTone`, `label`) and semantic `ui` presets including `ui.islandTile`, `ui.islandHeading`, `ui.islandTitle`, `ui.islandMuted`, and `ui.islandRow`.

## Share code between entries

User extensions can statically import [@bip/api](../packages/api/index.tsx), relative modules and ES modules installed in the extension's own `node_modules`. For example, install `pretty-bytes` with `npm install --ignore-scripts pretty-bytes@6.1.1` inside the extension. A shared `format.ts` can export a formatter for a widget and a search provider:

```ts
import prettyBytes from "pretty-bytes";
export const format = (bytes: number) => prettyBytes(bytes, { binary: true });
```

Bip never installs packages. It compiles `.ts`, `.tsx`, `.js`, `.jsx` and `.mjs` in memory, up to 128 files and 4 MiB per entry, with a 256 KiB limit per file. Imports and symlinks cannot lead outside the extension. Use ES modules without Node built-ins, CommonJS or dynamic imports. Packages share the extension's permissions. User extensions that declare `[access]` (`exec`, `net`, `secrets`, `clipboard`, `inherit_permissions`) stay disabled until you click **Approve** in **Manage Extensions**, and any change to `[access]` requires re-approval. Signed first-party extensions bundled inside Bip (`ai-usage` active by default, `amp` one-click installable) are trusted by the app's signature unless overridden on disk.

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

- In `Reset.ts`, `bip.action(async () => { await bip.state<number>("count", 0).set(0); return "Reset"; })` updates all copies (15 s call timeout). Returning a short string shows it briefly after the launcher closes.
- In `Search.ts`, `bip.search(q => q === "dozen" ? [{ id: "dozen", title: "One dozen", value: "12" }] : [])` adds a suggestion (2 s call timeout). Return inserts its value into the field. Bip accepts up to ten rows with distinct IDs and discards replies to old queries.
- In `Poll.ts`, `bip.action(async () => { await bip.storage.set("last", Date.now()); })` records each run (30 s call timeout; idle task engines shut down after 30 s). Use whole seconds, minutes or hours from `1s` through `24h`. A timer skips a tick if the previous call is still running.

## Host APIs & Manage Extensions

- **State & storage:** `bip.state<T>(key, initial)` shares reactive JSON up to 64 KiB across surfaces and hot reloads. `bip.storage.get`, `set`, and `remove` persist JSON (up to 64 keys of 64 KiB each, never secrets); use `bip.secrets` with `[access].secrets = true` for OS Keychain secrets.
- **Apps, URLs & Island:** `bip.apps.list()`, `bip.apps.frontmost()`, and `bip.apps.launch(bundleId)` inspect and launch apps; `bip.openUrl(url)` opens `http(s)` links in the default browser. `bip.island.push({ id: "build", title: "Building", progress: 0.4, when, sound })` and `bip.island.end("build", "Built", "done")` update extension-owned island activities with optional `"done" | "attention"` audio cues. Add your widget (`"<ext>/<widget>"`) to `[island].modules` to show it in the expanded island grid.
- **Keep awake:** Use `await bip.power.hold()` during a job and `await bip.power.release()` in `finally`. Each extension has one shared hold, even across multiple views. Disabling the extension releases it. An extension alone cannot move the pointer or keep a closed Mac awake.
- **Manage Extensions (palette):** Open **Manage Extensions** in the palette to install from the bundled catalog, a local folder, or an `https://` Git repo (every entry is dry-run verified and compiled before staging), **Verify** or **Update** installed extensions, edit inline **Settings**, toggle persisted enable/disable, approve/revoke `[access]`, inspect live engine telemetry/logs, reload, or remove user extensions.

On macOS and Windows, NSH's `AppView.load` synchronously copies process-wide UI sets, which otherwise include `bip-native` even with an explicit capability policy. [The shared loader](../ext/bip-native/src/extensions/surface_common.rs) limits that snapshot to `nsh/base` on the UI thread and immediately restores the two shell sets. Revisit the restore list if the shell adds another Rust UI set. This is in-process isolation, not protection against a native crash.

`fetch` and `WebSocket` can reach only hosts granted by `[access].net`. Bip keeps `websocket` in the release runner explicitly because NSH's build scans the shell, while Bip compiles extension code at runtime.
