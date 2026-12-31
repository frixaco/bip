# Bip TODO

Roadmap and task list for [Bip](docs/DESIGN.md) on `main`, structured **UI design first**, followed by closing remaining backend/design gaps, macOS verification & release, Windows (`M5`), and Linux (`M6`).

`docs/DESIGN.md` remains the source of truth for behavior. When a task and the design disagree, resolve it in `docs/DESIGN.md` in the same commit.

**Legend**
- `[x]` Implemented on `main` and covered by automated tests (or live verification noted inline).
- `[ ]` Open — needs design, code, or live hardware/VM proof.

---

## 1. UI/UX Design & Visual System (Start Here)

The visual system (`V5 Clean Pass`, 9 surfaces) is locked in `docs/DESIGN.md` and approved on Doop. Implementation proceeds top-down from tokens (`UI-02`) and primitives (`UI-03`) to every surface (`UI-04`–`UI-08`).

- [x] `UI-01a` **Bip visual language (`M1-16`)**: designed and locked V5 Clean Pass across all 9 surfaces (Home Palette, Calculator & ⌘K, Clipboard, Volume Mixer, Search Files, Dynamic Island, App Switcher, Cleaning Mode, Settings) and synced decisions into `docs/DESIGN.md` and `README.md`.
- [x] `UI-01b` **Bip app icon**: designed and wired `assets/icon/bip.svg` (`nsh.json` `"icon"`), built into `Contents/Resources/AppIcon.icns` by `scripts/package` and visually verified at 512×512.
- [x] `UI-02` **Design tokens, window materials & `theme.toml` (`M1-17`, `M1-19`)**: final V5 `theme.json` (light + dark tokens), `src/ui/tokens.ts`, `src/ui/glass.ts` (`windowMaterial()`, `windowBackdrop()`, `frosted()`, Liquid Glass on macOS 26+, opaque unfocused & Reduce Transparency fallbacks), and live-reloading `~/.config/bip/theme.toml` overrides (`crates/bip-core/src/config/theme.rs`, `theme.get` socket API, propagated to shell and extension views).
- [x] `UI-03` **Core `src/ui/` component library & icons (`M1-18`)**: build final styled primitives in `src/ui/` (search bar, 5-lens strip, rows, chips, buttons, inputs, switches, sliders, dropdowns, dialogs, `?` shortcuts overlay, gear-icon config tooltips, toasts/HUDs) with a real icon system, `testID`s, and accessibility labels.
- [x] `UI-04` **Palette, ⌘K panel & launcher cards (`M1-20`, `M1-24b`, `M3-25`–`M3-28`)**: style `748×476` Palette with locked 54px top bar (muted monochrome 16px leading icons across all 5 tabs) + 38px 5-lens strip (`All`, `Clipboard`, `Mixer`, `Files`, `Servers`), no footer bar (`?` button), reversed 64/36 File Search split with single `Quick Look` trigger, Calculator/Translation rows, icon-driven ⌘K action popover (no inline shortcuts, red trash destructive actions), Script Prompt & `bip://` link dialogs, generic Pinned + Recent rows, and default cards (warm-cached AI Limits Remaining rings + interactive Keep Awake card with icon-only menu bar for Automatic sessions). Also open the palette on the **display under the pointer** instead of `displays()[0]`.
- [x] `UI-05` **Feature views (`M1-52b`, `M2-36b`, `M4-25`, `M4-35`)**: style Clipboard History split view (`All Types ▾` + 3-row metadata + color/image previews + stale-while-revalidate status/entry caching for zero-flicker lens switching), Emoji grid, Volume Mixer (`100%`/`200%` markers, amber boost, clean Master card, zero indicator dots), Cleaning Mode ultra-minimal blackout/corner overlay (5 dots + `Esc × 5` + `Unlock`), and Manage Extensions.
- [x] `UI-06` **Dynamic Island (`M3-30`, `M3-36`)**: build the solid-black `620 pt` Dynamic Island with a unified 2-column / full-width tile grid driven by `island.modules` (`["ai-usage/limits", "servers", "shelf"]` by default, mixing built-ins and `<ext>/<widget>` tiles), warm island `AppView` cache across expand/collapse, forced-dark blackout theming for island extension views, top `Awake · <remaining>` + gear, scrollable Servers, full-width File Shelf with scrollable chips + `Drag All (N)` handle + drag-over-notch drop halo, inline volume/brightness HUD, and Reduce Motion support.
- [x] `UI-07` **Settings window & first-run onboarding (`M1-66`–`M1-68`, `M1-40`)**: style `920×600` Settings panes with gear-icon hover tooltips for TOML config paths (no inline `config.toml` pills or indicator dots, no stray trailing row dividers), dedicated **Permissions** pane with live TCC polling (Accessibility, Screen Recording, System Audio Recording, Clipboard History, Start at Login), seamless **Hotkeys** pane with inline click-to-record hotkey pills, inline aliases, searchable `+ Shortcut` target picker, and full `+ Command` editor (`Name & Icon`, multiline `Command`, `Run In` native folder picker, `Output`, up to 3 arguments, `Show in root search`, `⌘↵` save) backed by `commands.*` kernel RPCs (plus ⌘K shortcut recording), unified `island.modules` configuration (retiring hardcoded `launcher.usage`, `island.agents`, `island.show_ai_limits`, `island.widgets`, and `[sounds].agents`), clean direct-manipulation **Widgets** pane (smooth continuous edge-drag resizing across 12 columns `3..=12` and drag-to-reorder), dedicated **Extensions** tab (version, running/idle status, update, delete, enable/disable, verify/reload/logs, inline `[[setting]]` drawer, and install), Settings position persistence, and first-run onboarding window.
- [x] `UI-08` **App Switcher panel (`M4-41`, `M4-42`)**: align native Swift `SwitcherPanel.swift` to zero-chrome Liquid Glass tray with window thumbnails, amber selection rim, and clean `⌘Tab` switching (no header/footer bars or `H`/`Q` shortcuts). (Rust FFI state machine & Swift build verified; live macOS `⌘Tab`/ScreenCaptureKit rendering pending Section 3.)

---

## 2. Close Design-vs-Code Gaps & Finish macOS (M1–M4)

Items where `docs/DESIGN.md` specifies behavior not yet built (or diverging from the prototype-derived code on `main`).

### Core, Config, Hotkeys & CLI
- [x] `M1-01b` **Dev vs prod profile isolation**: `scripts/nsh run` isolates to `target/dev-profile/{config,data}` by default (keeping installed `Bip.app`'s config, socket, data, launch agent, and closed-lid guard untouched).
- [x] `M1-06b` **Socket subscriptions & event push**: extend `crates/bip-core/src/ipc.rs` beyond request/response so socket clients can subscribe to live `api::Event` streams (required for parity with NSH bridge and for `M6` Linux Quickshell).
- [x] `M1-09` **Login shell environment (`-ilc`)**: `crates/bip-platform/src/shell_env.rs` loads the user's login shell environment once asynchronously at launch (with process-group timeout and `[env]` overrides) for scripts, probes, and extension `bip.exec`.
- [x] `M1-10b` **Align data directory path**: standardized on `~/Library/Application Support/com.frixaco.bip` in both code and `docs/DESIGN.md`.
- [x] `M1-12b` **Offline `bip config check` & `bip config schema`**: allow `crates/bip-cli` to validate config and print schema directly without requiring a running Bip instance.
- [x] `M1-40b` **Hotkey conflict detection & ⌘K shortcut suppression (`M1-41`)**: Carbon `RegisterEventHotKey` reports structured `hotkeyConflicts` naming the conflicting chord, Settings/Palette surface conflict banners/toasts, and `suppressConflictingActions` hides/suppresses colliding built-in shortcuts when `[hotkeys]` claims them (live Carbon conflict against another running app remains in Section 3 `M1-42`).
- [x] `M1-43b` **Script `# bip.icon` header**: parse and render `# bip.icon` from script headers.

### Files, Calculator & System Actions
- [x] `M2-02b` **File search default root**: settled opt-in (`roots = []`) on first launch in both `config/settings.rs` and `docs/DESIGN.md` to avoid unexpected macOS TCC folder prompts at launch, with one-click Add Home (`~`) in Settings.
- [x] `M2-22b` **Configurable exchange rate sources**: expose `[calculator]` rate source URLs in config schema so fiat/crypto providers can be replaced.
- [x] `M2-27a` **Full system actions list**: locked the 12 macOS system actions (`lock`, `sleep`, `restart`, `shut-down`, `log-out`, `toggle-appearance`, `toggle-bluetooth`, `mute`, `hide-others`, `eject`, `empty-trash`, `quit-all`) in `docs/DESIGN.md` as the complete M2/M4 set.

### Extensions (`M3`)
- [x] `M3-04` **Engine idle shutdown & resource limits (`M3-07`)**: 30s idle reaper (`tasks.rs`), 2s `bip.invoke` call timeout & `nsh_engine::Limits` (256 MiB heap, 2s JS budget, 4 MiB stack), and live per-extension runtime telemetry/logs verified in unit tests.
- [x] `M3-06` **State-preserving module patches (optional)**: evaluated and settled in `docs/DESIGN.md` — keep whole-extension reload on save in packaged builds rather than shipping NSH's `dev` hot-patch feature.
- [x] `M3-09` **`[access]` consent flow & NSH capability enforcement (`M3-10`)**: `extension.toml` `[access]` (`exec`, `net`, `secrets`, `clipboard`, `inherit_permissions`), digest-verified `ext_grants` persistence in `StateDb` v2, Manage Extensions Approve/Revoke controls, and NSH `Capabilities` generation (`network.hosts`, `webview`, gated `host` methods).
- [x] `M3-12` **Complete remaining `@bip/api` surface (`M3-13`, `M3-15`, `M3-17`, `M3-20`, `M3-38`)**: implemented `bip.exec`, `bip.secrets`, `bip.fs` (cap_std sandboxed), `bip.clipboard` (`[access].clipboard`-gated), `bip.launcher` (`toast`/`hud`/`close`/`pushView`), `bip.hotkeys` (`list`), `bip.audio` (`snapshot`/`setAppVolume`/`setAppMuted`), and V5 `@bip/api` `ui` presets.
- [x] `M3-24b` **Manage Extensions polish**: persisted enable/disable & provenance (`StateDb` v3 `ext_state`/`ext_settings`), live engine state (`Running`/`Idle`), call count, 256 MB limit, collapsible recent logs drawer, inline **Settings** drawer rendered from `[[setting]]` (`bool`, `string`, `choice`, Keychain `secret`), **Install** (bundled catalog, local folder, or HTTPS Git repo with dry-run compile verification before staging), **Verify**, **Update**, and scoped `Extensions.remove(name)` with confirmation dialog.
- [x] `M3-45` **First-party extensions (`M3-50`, `M3-51`)**: full migration of `extensions/ai-usage` (bundled & active by default via app-signature trust, Codex + Antigravity + optional Claude Keychain setting, `<Ring>` gauges on both launcher & island) and `extensions/amp` (bundled & one-click installable from Manage Extensions, threads + Keychain `api_token` + `sounds` setting + island `push`/`end` sound cues) to `@bip/api`-only extensions, backed by event-driven `notify` watching (zero 400 ms polling), 30 s `[[background]]` timeout, and warm island `AppView` caching.
- [ ] `M3-29` **Floating widget panels (decision)**: confirm with owner whether to keep out of scope or design placement.

### Island, Mixer & Shelf (`M4`)
- [x] `M3-42` **`[island]` unified tile grid & per-line toggles**: unified `island.modules` list ordering built-ins (`servers`, `shelf`) and extension tiles (`ai-usage/limits`, `amp/threads`, `<ext>/<widget>`) in one 2-column (`half`) / full-width (`full`) grid, plus per-line toggles (`show_awake`, `show_servers`, `show_shelf`, `show_media_hud`).
- [x] `M4-31b` **Mixer opt-in for Discord & Teams**: allow explicitly opting Discord/Teams into per-app mixing via settings/confirmation instead of permanently excluding them.
- [x] `M4-51` **Native file shelf drag-out**: added native macOS `NSDraggingSession` drag-source (`crates/bip-platform/src/island/drag.rs` + `ext/bip-native/src/drag.rs` `<FileDragSource>`) wired to individual shelf chips and `Drag All (N)` handle (live Finder drop verification pending Section 3).

### Updates & Distribution (`M2` / `M4`)
- [x] `M2-41` **Auto-updater (`M2-42`, `M2-43`, `M4-56`)**: signed OTA `.nshpkg` patched updates (`checkForPackage`/`downloadPackage`/`restartToPackage`), zstd delta whole-app updates (`nsh.json` `"updater"` with `github: "frixaco/bip"`, `source: "runtime"`, `allowHttp: true`, Ed25519 `publicKey` & `packages.roots`), `scripts/release-patch`, `scripts/local-patch` (local loopback TSX delivery without rebuilding Rust or resetting TCC), `Kernel::open` Keep Awake/Mixer restart-snapshot restoration, "Restart to Update" palette row & tray menu item, and Settings → General update controls.
- [ ] `M2-40` **Signed, notarized GitHub Release**: set up Developer ID signing + Apple notarization (`spctl -a -vv`, `stapler validate`) and signed update manifest on GitHub Releases. (Note: current local Developer ID cert expires `2027-02-01`.)

---

## 3. macOS Hardware, VM & Performance Verification

Items that cannot be verified headlessly or need dedicated measurement/VM runs before replacing Tinycast, Vorssaint, and FinderTab for good.

- [x] `G-2` **`scripts/prove` & `scripts/demo` (`M1-15`)**: synthetic isolated demo profile (`target/demo-profile`, zero personal data) and reproducible 22-check `scripts/prove` runner verified end-to-end.
- [ ] `G-4` **Disposable macOS VM**: set up macOS test VM (including macOS 26 if possible) for destructive actions (`restart`, `shut-down`, `log-out`, `empty-trash`, `quit-all`, fresh sudoers install).
- [x] `M1-70` **Performance & resource budgets (`M2-11`, `M4-57`)**: added `scripts/bench` + `crates/bip-core/examples/bench.rs`; measured release build — catalog fuzzy p95 `0.049 ms` (≤ 8 ms), 20k-file search p95 `1.460 ms` (≤ 30 ms), IPC p95 `0.062 ms`, core RSS `14.12 MB` (`30.73 MB` w/ 20k index), live packaged `Bip.app` idle CPU `0.0%` (< 0.1%) and idle RSS `123.3 MB` (≤ 150 MB). (Hotkey-to-palette glass latency & real home-folder p95 remain live checks.)
- [ ] `M1-42` **Live macOS permission & input checks**: verify Carbon hotkeys under Secure Input, physical `⌘Space`/`⇧⌘C`/`⌥1`/`⌥2`, pasteboard `Always Allow` prompt trigger, launchd login/crash-loop recovery (`M1-63`–`M1-65`), and cleaning mode power-button/Touch ID behavior (`M4-27`).
- [ ] `M4-34` **Live audio & closed-lid checks (`M4-16b`, `M4-33`, `M4-37`)**: measure Core Audio tap latency on built-in speakers vs Bluetooth (decide Bluetooth slider policy), multi-channel output gain, headphone-disconnect pause, and closed-lid heat cutoff + open-lid display idle timer.
- [ ] `M4-58` **Daily-driver cutover (`M1-71`, `M2-44`, `M3-53`)**: migrate `~/.config/bip-prototype` → `~/.config/bip`, install signed `Bip.app` in `~/Applications`, complete one-time Accessibility + closed-lid setup, and retire Tinycast, Vorssaint, and FinderTab.

---

## 4. Already Built on `main` (Verified Baseline)

Implemented across `crates/bip-core`, `crates/bip-platform`, `crates/bip-calc`, `crates/bip-cli`, `ext/bip-native`, and `src/` with local tests and boundary checks.

### Groundwork, Kernel & Infrastructure
- [x] `G-1` Pinned NSH `0.12.0` in `scripts/nsh`, `scripts/nsh.ps1` and `ext/bip-native`. The SDK wrappers use isolated dev/test profiles and fingerprint the theme and extension API embedded in Rust.
- [x] `M1-01` Workspace layout (`bip-core`, `bip-platform`, `bip-calc`, `bip-cli`, `ext/bip-native`, `App.tsx`, `src/`), accessory app (`LSUIElement`), no Dock icon.
- [x] `M1-02` Local verification with `scripts/check-boundaries`, `scripts/check-tests`, `cargo test --workspace`, `scripts/nsh check`, and `scripts/nsh test tests/*.test.ts*`.
- [x] Local release dry run on Apple silicon: `codesign` verified the Mac archive's app, `llvm-readobj` found no Visual C++ redistributable imports in either Windows x64 executable, and NSH verified the signed patch, both archive hashes and update selection. Running this cross-build on Windows and delivering it through GitHub Releases remain unverified.
- [x] `M1-03` Automated boundary enforcement (`scripts/check-boundaries`).
- [x] `M1-04` Packaging script (`scripts/package`) bundling `Bip.app`, `Contents/Helpers/bip`, `Contents/Library/LaunchAgents/com.frixaco.bip.agent.plist`, Extension SDK, Hardened Runtime signing, and `codesign --verify --deep --strict`.
- [x] `M1-05` Unified kernel API (`crates/bip-core/src/api.rs`) & typed `Event` stream behind trait-abstracted `bip_platform::Platform`.
- [x] `M1-06` Private Unix socket (`0700` dir / `0600` socket, `getpeereid` owner check, protocol version handshake, single-instance lock) & `bip` CLI (`M1-08`).
- [x] `M1-10` Persistent SQLite `StateDb` (`crates/bip-core/src/store.rs`) & clipboard store with schema versioning and forward migrations.
- [x] `M1-11` Layered TOML config (`config.toml`, `config.d/*.toml`, `os/macos.toml`, `hosts/<hostname>.toml`, `BIP_CONFIG_DIR`), schema validation (`M1-12`), live reload through symlinks (`M1-13`), and comment-preserving `toml_edit` writes (`M1-14`).
- [x] `M1-63`–`M1-65` Bundled LaunchAgent (`SMAppService`), engine-thread panic hook, start marker, safe-mode extension disable after consecutive crashes, and 5-crashes-in-10-minutes halt (unit-tested; live login/reboot proof in Section 3).

### Launcher, Catalog, Hotkeys, Scripts & Clipboard
- [x] `M1-21`–`M1-27` Palette Esc flow, `reopen_within` state persistence, in-memory `Catalog` with `neo_frizbee` fuzzy matching, action lists + ⌘K panel, and Quit row (`M1-69`).
- [x] `M1-28`–`M1-36` macOS app discovery + localized names + folder watching, running-app markers & actions (hide/quit/force-quit/restart/uninstall), frecency + query-memory ranking, wrong-keyboard-layout matching via TIS input sources, two-step sync/async results, suggestions, hide/reset ranking.
- [x] `M1-37`–`M1-38` Customizable global `[hotkeys]` via Carbon `RegisterEventHotKey`, live diff re-registration, `bip.toggle`, `app:<bundle>` focus/hide/launch without flashing palette, and `cmd:`/`clipboard.history` bindings.
- [x] `M1-43`–`M1-47` Script commands in `commands/` (`silent`, `hud`, `output` streaming, `# bip.cwd` working folder, up to 3 positional arguments without shell interpolation, timeout, `responsibility_spawnattrs_setdisclaim`, opt-in `inherit_permissions` with content-digest approval, in-app Command Editor & `commands.*` CRUD RPCs, script actions).
- [x] `M1-48`–`M1-61` Clipboard history: opt-in & pasteboard permission flow, concealed/transient/`ignore_apps`/self-write filters, `max_item` size cap, multi-format capture, kinds (`text`, `link`, `email`, `color`, `image`, `files`), FTS5 trigram + short-query search, pin/dedupe, paste/copy/plain/PNG/edit/rename/delete/timed-delete/open/reveal/Quick Look/share, on-demand Vision OCR, retention aging, sparse/missing file handling.
- [x] `M1-62` Accessibility full-access vs chosen-apps detection on macOS 27.3+, Reveal Bip in Finder, and auto-return on approval.

### Files, Calculator, Translation, Quicklinks, Emoji & Links
- [x] `M2-01`–`M2-09` Background `fff-search` + `zlob` file indexer with excludes, warm-start snapshot, live FS watcher, re-ranking, Search Files view + preview, main-list top-5 hits from 3rd char, hidden toggle (`⇧⌘.`), and file actions.
- [x] `M2-12`–`M2-25` Pure `crates/bip-calc` engine (no clock/network): arithmetic, SI units, bases, percentages/tips/splits, pace/pitch, dates, IANA time zones, daily cached Frankfurter + `currency-api` fiat/crypto rates, regional formatting, calculator history, and macOS on-device inline translation.
- [x] `M2-26`–`M2-39` macOS System Settings panes + `.searchTerms` controls, 12 system actions with confirmation tokens (`[actions].confirm`), favorites + ordering, aliases, quicklinks with placeholders, built-in `g`/`yt`/`gh`/`tr` shortcuts, `[web_search]`, Unicode/CLDR emoji search + grid + skin tones + pins/keywords, and `bip://` deep links with Cancel / Run Once / Always Allow confirmation.

### Extensions, Cards & Dynamic Island
- [x] `M3-01`–`M3-05` Extension manifest validation (`[[widget]]`, `[[setting]]`, `default_enabled`), `cap_std`-sandboxed ES module bundler (relative + local `node_modules`), embedded `AppView` `<ExtensionSurface>` with warm island cache, event-driven `notify` hot reload on save, 64 KiB JSON `bip.state()` cross-surface state, `bip ext new`/`reload` CLI scaffolding, and background/search/action task runners.
- [x] `M3-25`–`M3-28` Launcher 12-column widget row engine (1–2 rows, keyboard nav, ⌘K resize/move/hide/show), built-in Keep Awake / Now Playing cards, and extension cards (default `ai-usage/limits`).
- [x] `M3-30`–`M3-44` Dynamic Island window (`aboveDock`, `box-none`, full-screen hide, hover/click open, trackpad haptics), activity priority & `bip island push`/`end` with optional `sound` cues (`M3-52`), unified `island.modules` tile grid, dev servers (`lsof` + `processes` + open/copy/stop/force-stop), file shelf (drop/list/copy/reveal/remove), and volume/brightness media-key tap with Vorssaint conflict detection (`M4-52`–`M4-54`).

### Keep Awake, Cleaning, Mixer & App Switcher
- [x] `M4-01`–`M4-22` Keep Awake sessions (manual/timed/clock/extend/resume across restart, `display_may_sleep` + Lock Screen warning, battery cutoff, power/display/app automation + any/all + suppression + unplug delay + pause-while-locked + pointer mover, notifications, tray icon with countdown, closed-lid `pmset` sudoers setup + independent `--lid-guard` helper + journal recovery + display-off + thermal cutoff, verified live on AC).
- [x] `M4-23`–`M4-26` Cleaning mode kernel HID event tap (full Accessibility + Secure Input checks, 5× Escape within 6s or Unlock button, blackout + compact visible modes, fail-open).
- [x] `M4-28`–`M4-38` Core Audio process taps (0–200% quadratic gain + lookahead limiter, DAW/call-app denylist, permission check, tap-on-change lifecycle, device/rate rebuild, master volume & output picker, Now Playing via private service, headphone-disconnect mute/pause + crash recovery).
- [x] `M4-39`–`M4-45` macOS App Switcher (`⌘Tab` session event tap without disabling macOS shortcut, ScreenCaptureKit window previews, `window_pictures` & `hide_apps_without_windows` modes, Secure Input fallback, `bip.windows` API).

---

## 5. M5: Windows (Active UI Target)

Done when M1–M4 features (except macOS-only App Switcher and Dynamic Island) pass on Windows 11. Linux/Quickshell (`M6`) is deferred until after Windows ships.

- [x] `M5-00` **Cross-platform & Windows prep**: gated all macOS/AppKit/Unix code in `crates/bip-platform` behind `#[cfg(target_os = "macos")]` and added the `Windows` backend foundation (`crates/bip-platform/src/windows.rs`, `Native` re-export, `%APPDATA%\bip` / `%LOCALAPPDATA%\bip`, `ms-settings:` routing, pure-Rust SHA-256), abstracted `LocalSocket` onto cross-platform `LocalStream` (zero `std::os::unix` in `bip-core`), moved `fff-search`/`rkyv`/`zlob` to shared `bip-core` deps, enabled `os/<os>.toml` + Windows drive paths in `[files].roots` + Windows file excludes + canonical clipboard MIME types, closed non-Quickshell socket API parity (`settings.get`, `hotkeys.conflicts`, `login.status`, `icon`, `link`, `confirmation.cancel`, `perform`, `calc.text`, `emoji.tones`, `clipboard.status`, `clipboard.search`), exposed kernel `capabilities` to drive OS-agnostic TSX views (`src/state/commands.ts` `windows`/`other` chords, Explorer/Recycle Bin labels, 0–100% mixer cap, Settings/Onboarding/Bindings/Quick Look/Dynamic Island capability gating), added `mise.toml` (`zig = "0.17.1"`), pinned SHA-256 hashes in `scripts/nsh.ps1`, and verified full workspace `cargo test --workspace --locked` (190 tests) + `scripts/nsh.ps1 check` on Windows 11 and in `.github/workflows/ci.yml`.
- [x] `M5-01` Settled Windows design on Windows 11: Dynamic Island is macOS-only (Decision 12, gated via `capabilities.supportsIsland`); pinned `nsh-windows-{x86_64,arm64}.zip` SHA-256 in `scripts/nsh.ps1`; local `mise.toml` installs Zig `0.17.1`; script commands run `.ps1`/`.cmd`/`.bat`/`.exe` natively; Windows login uses `HKCU\...\Run` and crash recovery uses `Recovery` + panic hook; closed-lid mode uses `powercfg` lid action.
- [x] `M5-02` Verified NSH Win32 palette live on Windows 11 (`748×476`, crisp rounded opaque surface without DWM corner bleed, `RegisterHotKey` `Alt+Space` toggle with foreground activation and focus return to previous window on hide, and frameless embedded `nsh-platform-windows` `AppView` rendering live `ai-usage/limits` rings in `ext/bip-native/src/extensions/surface_win.rs`).
- [x] `M5-03` Windows packaging & installer (`scripts/package.ps1` + `packaging/windows/bip.iss` Inno Setup 6) bundling `Bip.exe`, `bin\bip.exe` (with Windows `ExtensionSDK` scaffolding in `bip ext new`), `Extensions/{ai-usage,amp}`, `ExtensionSDK/`, and `LICENSE` into `out/Bip/`, portable/updater `Bip-0.1.0-windows-x86_64.zip`, and per-user `Bip-0.1.0-windows-x86_64-setup.exe` (Start Menu shortcut, `bip://` protocol, `App Paths`, `REG_EXPAND_SZ` `PATH`, Start at Login, optional Authenticode signing, and clean upgrade/uninstall), verified live end-to-end on Windows 11.
- [x] `M5-04` Named pipe IPC (`LocalStream` / `LocalSocket` on Windows with user-only SDDL DACL, single-instance `FILE_FLAG_FIRST_PIPE_INSTANCE`, overlapped timeouts, and `PeekNamedPipe` EOF detection), verified end-to-end across all 11 IPC, event-subscription, transport-parity, and `bip.exe` CLI tests (`%APPDATA%\bip` / `%LOCALAPPDATA%\bip`).
- [x] `M5-05`–`M5-09` Palette focus return (`focus.rs`), Acrylic/opaque popovers (`glass.ts` + `reduce_transparency()`), global hotkeys (`RegisterHotKey` message thread in `hotkeys.rs` with live diff + conflict reporting), classic + packaged Apps discovery (`Shell:AppsFolder` COM + `IShellItemImageFactory` PNG icons + `EnumWindows` running/toggle/hide/quit/force-quit/restart in `apps.rs`), script commands (`.ps1`/`.cmd`/`.bat`/`.exe`/extensionless + `bip.exec` in `commands.rs`).
- [x] `M5-10`–`M5-12` Clipboard capture (`clipboard.rs` with `GetClipboardSequenceNumber`, `ExcludeClipboardContentFromMonitorProcessing` + `CanIncludeInClipboardHistory` + `com.frixaco.bip.history` privacy filters, text/PNG/DIB/CF_HDROP), paste (foreground restore + `SendInput` `Ctrl+V` + elevated-window UIPI detection), Start at Login (`HKCU\...\Run` in `login.rs`).
- [x] `M5-13`–`M5-15` Windows Settings (`ms-settings:` 19-pane catalog), system actions (`lock`, `sleep`, `restart`, `shut-down`, `log-out`, `toggle-appearance`, `toggle-bluetooth`, `mute`, `hide-others`, `eject`, `empty-trash`, `quit-all`), Recycle Bin trash (`SHFileOperationW` `FOF_ALLOWUNDO`), file actions (`duplicate`, `terminal`, `copy-file`, `paste-file`, `info`, `open-with`), file search, calculator regional IANA timezone & currency + `curl.exe` HTTPS exchange rates, quicklinks, emoji, `bip://` links.
- [x] `M5-16` Windows auto-updates (`UpdateTarget::WindowsX64` in `crates/bip-core/src/updater.rs`, `nsh-updater.json` / `.nshpkg` + `Bip-0.1.0-windows-x86_64.zip` archive in `scripts/package.ps1`). Verified on Windows 11 with NSH 0.11 and an isolated signed loopback feed: the palette installed a full code package, Settings installed a delta, the patch survived relaunch, and Bip rejected a mismatched manifest signature. Live GitHub Releases delivery remains untested.
- [x] `M5-17`–`M5-21` Extension host (`nsh-platform-windows` `AppView` + `surface_win.rs`), Windows Credential Manager secrets (`secrets.rs`), launcher cards (AI Usage / Amp), and Palette Dev Servers (`GetExtendedTcpTable` + `EnumProcesses` in `processes.rs`).
- [x] `M5-22`–`M5-26` Keep awake (`PowerCreateRequest` + `GetSystemPowerStatus` + `EnumDisplayMonitors` + `powercfg` lid action & journal in `power.rs`), cleaning mode (`WH_KEYBOARD_LL` keyboard hook in `cleaning.rs`), WASAPI per-app mixer (0–100% `ISimpleAudioVolume` + `IAudioEndpointVolume` + `IPolicyConfig` output switching in `audio.rs`), Now Playing (WinRT SMTC) & headphone disconnect pause (`HeadphoneAudio` in `audio.rs`).
- [x] `M5-28` Windows budgets and live feature walkthrough verified on Windows 11 (`cargo run --release -p bip-core --example bench`: catalog fuzzy `0.060ms` p95 `<= 8ms`, 20k-file search `14.070ms` p95 `<= 30ms`, Named Pipe IPC `0.301ms` p95, RSS `11.23 MB` / `21.97 MB` `<= 150 MB`; full workspace Rust tests + `87/87` UI tests + live desktop visual verification of Home Palette, Calculator, App Search, WASAPI Volume Mixer, Dev Servers, Clipboard, Settings, `Alt+Space` global hotkey + focus return, and `bip.exe` Named Pipe CLI).

---

## 6. M6: Linux (Daemon + Quickshell / Omarchy — Deferred)

Deferred until after Windows (`M5`) ships. Done when palette, island, and cleaning mode work on Omarchy & plain Hyprland, then KDE, Sway, niri, and COSMIC. No Linux code before M5 ships (except Spike 6).

### Spike 6: Quickshell on Omarchy
- [ ] `S6-1`–`S6-7` Omarchy 4.6 test environment; measure QML palette search latency over socket (target ≤ 8 ms, decides whether `cxx-qt` Rust QML plugin is needed), memory of second Quickshell process, focus return, QML reload on save, and Hyprland `GlobalShortcut` Lua integration.

### Daemon & Quickshell UI
- [ ] `M6-01`–`M6-06` Review Linux design after Spike 6; build `bip daemon` (no GTK), `Bip.qml` socket client (calls, subscriptions, reconnect, version check), Quickshell supervisor, optional `cxx-qt` plugin, and theme-over-socket QML controls.
- [ ] `M6-07`–`M6-19` Layer-shell palette + ⌘K, `bip hyprland install` Lua bindings + `GlobalShortcut`, `.desktop`/Flatpak apps, scripts, Wayland `data-control` clipboard + Hyprland paste (`Ctrl+Shift+V` in terminals), file search within inotify watch limits, Omarchy menu entries + `theme = "omarchy"`, calculator, quicklinks, emoji, `bip://`, settings.
- [ ] `M6-20`–`M6-24` QML extensions (`qml` manifest key + background tasks), black-pill island, AI Usage from Omarchy collectors + Amp, dev servers, file shelf.
- [ ] `M6-25`–`M6-29` Keep awake (`systemd-logind` + `org.freedesktop.ScreenSaver`), closed-lid lock, cleaning mode (`ShortcutInhibitor`), PulseAudio/PipeWire per-app mixer (with boost), MPRIS Now Playing & headphone pause.
- [ ] `M6-31`–`M6-37` Release packaging (`quickshell` dependency), plain Hyprland, KDE Plasma, Sway, niri, COSMIC, and Omarchy budgets/walkthrough.

---

## Backlog (Post-M4)

Not designed yet: snippet expansion, window management, menu bar search, window switching by search, modifier-only/hyper hotkeys, per-app audio output routing.
