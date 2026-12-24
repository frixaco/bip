# Tinycast

Tinycast is a macOS 26+ launcher and desktop utility in Swift by abue-ammar, licensed AGPL-3.0. This file was written from its repository at revision `b20ff2f` (2026-12-19); the installed app is 0.22.0. It describes behavior, defaults, numbers and placement in plain words so that nobody building bip needs Tinycast's source open, and it copies none of its code or data tables.

Paths in backticks are relative to the Tinycast repository. "User docs" means `website/content/docs/`, "internal docs" means `docs/`. Where the two disagree, the source wins and the conflict is listed under [Not verified](#not-verified).

## Where things are

| Surface | Opened by | Display and position | Size | Top to bottom | Closed by, and where focus goes |
| --- | --- | --- | --- | --- | --- |
| Palette, compact (default mode) | Show Launcher hotkey, menu bar item, `tinycast://`, a command's hotkey | Display under the pointer (setting on) or the menu-bar display (off). Centered horizontally on the visible frame; top edge 18% of the visible height below its top; grows downward | 750 wide, 56 tall (36 pt search row plus 10 pt above and below), plus a 4 pt transparent margin | One row: mode glyph, search field, then zero to four round shortcut buttons | Escape on an empty field, ⌘W, the same hotkey, or clicking anywhere else (the panel hides when it loses key). It never activated Tinycast, so the previous app keeps focus |
| Palette, expanded | Typing or ↓ in compact; always in Expanded mode | Same anchor; only the height changes, the top edge never moves | 750 × 475 at default size; Large and Larger scale by 10% and 20% | Header (back chevron or magnifier, search field, inline argument chips, Quick AI hint), the results list filling the whole panel under floating header and footer, footer 52 pt: menu circle left, primary action with ↵ and Actions (⌘K) right, "Paste to App" where relevant | As above. Escape walks back one screen first |
| Launcher root, empty query | Opening the palette | Inside the palette | Widget row 64 pt | Widget row (if set), meeting join card, Favorites, Meetings, Suggestions (up to 5), then one section per kind | |
| Launcher root, typed query | Typing | Inside the palette | Up to 200 ranked rows | Calculator or color card, or Open in Browser, then Results, then a category listing if the query names one, then Files (up to 5), then "Use … with" fallback rows | |
| Actions menu | ⌘K, right-click | A child window of the palette, hung from the footer's bottom-right corner | 276 wide (footer menus add 30) | Optional search field, then the selection's actions grouped by kind, with key chips | Escape (clears its search first), a click outside, running a row. Focus returns to the search field |
| Clipboard History | Its hotkey, Tab from the launcher, menu bar item, launcher row | Palette screen | List column 290 wide; preview fills the rest | Header with type filter at the right (⌘P); Pinned section, then entries grouped by date; preview pane on the right | Escape or the hotkey again. Paste closes the palette, re-activates the previous app and sends ⌘V |
| Search Files | Its hotkey, launcher row, "Use … with" fallback (query carried) | Palette screen | List left, preview right | Header with type filter; Recent (20 newest files) or Results; preview with file, name, location, type, size, dates | Escape. Opening a file closes the palette |
| Emoji & Symbols | Its hotkey or launcher row | Palette screen | 6 to 10 columns, default 8 | Category menu in the header (⌘P); Pinned, Frequently Used (at most two rows), then categories | Escape. Paste closes and pastes into the previous app |
| Calculator History, Search Quicklinks, Search Custom Commands, Search Snippets | Their commands | Palette screens; the browsers list left, details right | | | Escape returns to the launcher with its query |
| Command Output window | A custom command with Show output on, or Run Shell Command | Ordinary titled window | Opens at 720 × 460 | Command name, its text, live log, footer with status, outcome, elapsed time, Copy and Stop or Run Again | Escape closes it without stopping the command |
| Confirmation dialog | Gated custom command, five system actions, deep link consent, imports | Tinycast's own borderless panel one level above the palette; the palette hides first | 420 wide (compact form 290) | Icon, title, message, buttons with Cancel on the left | Return clicks the main button, Escape cancels. One dialog at a time |
| Message pill | Results of actions such as "Trash Emptied", errors, settings-file issues | Bottom center of the palette's display rule (pointer or menu-bar display), 48 pt above the visible frame's bottom | Up to 420 wide | One line, glyph trailing | Fades after 2.4 s, or 6 s when it carries a button |
| Volume HUD | Volume and mute system actions | Display under the pointer, centered, 12% of the visible height above the bottom | 200 × 100 | Level bar and number, "Muted" at 0 | Fades after 1.6 s |
| Settings window | ⌘, in the palette, menu bar item, Tinycast Settings command | Normal resizable window, frame autosaved | Opens at 900 × 700, sidebar 232 | Search field and sidebar of panes left, the pane's form right | Closing it ends its process |
| Menu bar item | Always, unless Show in menu bar is off | Menu bar | | Open Tinycast, Clipboard History (while on), Check for Updates…, Support Tinycast…, Settings…, Quit Tinycast | |

The palette is a borderless non-activating panel at one level above the modal-panel level, on every Space and over full-screen apps. Menus are separate child windows so they follow a drag and are never clipped. The panel is created on first use, not at launch. (`docs/ui.md`, `Tinycast/Palette/PalettePanel.swift`, `Tinycast/Palette/PalettePlacement.swift`, `Tinycast/DesignSystem/Theme.swift`, `Tinycast/Platform/WindowLevel.swift`, `Tinycast/Windows/HUD/HUDPresenter.swift`, `Tinycast/App/AppCore.swift`)

Drag to move the launcher is off by default. When on, the empty header area, the top strip and the search field while empty are drag handles. A drop snaps to the center line within 8 pt and to the home or vertically centered height on that line, only when moving slower than 600 pt/s. A drop elsewhere is saved per display, relative to that display's visible top-left, and is dropped when less than 44 pt of the bar would be visible. Positions are not in backups. (`docs/features/palette.md`, `Tinycast/Palette/PalettePlacement.swift`)

## Keys

Tinycast ships with no global shortcuts at all; Show Launcher defaults to None, and onboarding asks for one. (`website/content/docs/reference/hotkeys.md`, `website/content/docs/reference/settings.md`)

| Where | Key | Does |
| --- | --- | --- |
| Global | the Show Launcher hotkey | Opens the launcher; a second press while the launcher is showing hides it. Pressed on another screen, it switches to the launcher |
| Global | a command's hotkey | Opens that screen; a second press while it shows closes it |
| Global | an app's hotkey | Hides the app if it is frontmost; otherwise opens it the way a Dock click does |
| Palette | ↵ / ⌘↵ / ⌘K | Main action / second action (Show in Finder or Copy) / Actions menu |
| Palette | ↑ ↓, ⌃N ⌃P, ⌃F ⌃B | Move selection; Emacs pairs map to arrows; with any extra modifier they are ignored |
| Palette | Tab | Launcher → Quick AI (sends the typed text) → Clipboard → launcher; on a row with arguments it walks the fields first |
| Palette | Escape | Clear the query, then pop one screen, then hide |
| Palette | Delete in an empty field | Pop one screen, never close |
| Palette | ⌘Escape | Back to root search from any depth (needs Accessibility) |
| Palette | ⌘, / ⌘W | Settings / close |
| Launcher | ⌘1 … ⌘9, ⌘0 | Open favorite 1 to 10, by physical key position; holding ⌘ for 400 ms shows the numbers |
| Launcher | ⇧⌘F, ⌥⌘↑/↓, ⇧⌘H | Toggle favorite, move favorite, hide from search |
| Launcher | ⌘R, ⌃⇧Q, ⌃⌥⇧Q | Restart, quit, force quit a running app |
| Launcher | ⌘E, ⇧⌘C | Edit a quicklink or custom command; copy deep link |
| Calculator card | ↵, ⌘↵, ⇧⌘↵ | Copy answer, put answer in the search field, copy the whole calculation |
| Clipboard | ↵, ⌘↵, ⌃⌘↵, ⌥↵ | Paste, copy, paste as plain text, paste and keep open |
| Clipboard | ⌘P, ⌘., ⌘E, ⌘F, ⌘Y, ⌘1…⌘0, ⌃X, ⌃⇧X | Filter, pin, edit, show in Finder, Quick Look, paste pin 1 to 10, delete, delete all |
| Search Files | ↵, ⌘↵, ⌘Y, ⌘P, ⇧⌘C, ⇧⌘V, ⌥⌘C, ⌃⌘C, ⌃X | Open, reveal, Quick Look, filter, copy file, paste file, copy name, copy path, trash |
| Emoji | ↵, ⌘↵, ⌥↵, arrows, ⌘0 ⌘+ ⌘- | Paste, copy, paste and keep open, grid moves in four directions, zoom |
| Dialogs | ↵ / Escape | Main button / cancel, on every dialog including deletes |

Letter chords resolve through the current ASCII layout, so a Russian or Japanese input source does not break ⌘K. (`website/content/docs/reference/shortcuts.md`, `website/content/docs/palette.md`, `Tinycast/Palette/PaletteCoordinator.swift`)

## Features

### Palette and screens

Every screen is one panel. A screen opened from the launcher by name pushes over it; a screen opened by its own hotkey while the palette is hidden opens alone, with nothing behind it. Each frame on the stack keeps its mode, query and selected row. Tab's ring never grows the stack past two. The palette remembers the app, key window and paste target at the moment of summoning and keeps them across screen switches. (`docs/features/palette.md`)

| Setting | Default | Choices |
| --- | --- | --- |
| Window mode | Compact | Compact, Expanded |
| Compact Shortcuts | Clipboard History, Emoji, Search Files, Search Quicklinks | 0 to 4 from 8 commands |
| Pop to Root Search | Immediately | Immediately, 5, 15, 30, 60, 90 s |
| Escape Key Behavior | Navigate back or close | Close window and pop to root |
| Follow the cursor across displays | On | Off uses the menu-bar display |
| Drag to move the launcher | Off | On |
| Interface size | Default | Large (+10%), Larger (+20%) |
| Auto-switch input source | None | Any installed source; restored on close unless you changed it meanwhile |

Edge cases: Return is handled by the palette, never by the search field, so the field's text is not selected again after a screen change. Pasted multi-line text becomes one line. While an input method is composing, arrows, Tab and Escape go to the IME. A click that closes a menu is swallowed through its release so it cannot hit the row underneath. The display rule deliberately never uses "the screen with keyboard focus", because that follows the last-clicked app. It finds the display with the menu bar by its zero frame origin, and the pointer test treats each display's top row as belonging to it. Within the Pop to Root delay, reopening restores the previous screen and query. (`docs/features/palette.md`, `website/content/docs/palette.md`)

### App search and ranking

Apps come from search scopes scanned one folder deep, plus `Contents/Applications` and `Contents/Developer/Applications` inside a bundle (Xcode's Instruments and Simulator). The defaults are `/Applications`, `/System/Applications`, both Utilities folders, `/System/Library/CoreServices/Applications`, the Preboot cryptex folder where Safari really lives, `~/Applications`, and Finder's bundle alone. Hidden files are skipped, which is why `/Applications/Safari.app` (a hidden symlink) is not seen. There is no folder watcher: the index rescans every time the launcher opens, and when scopes change; overlapping scans collapse into one. Names are cached per bundle and re-read only when the bundle's modification date changes. (`docs/features/launcher.md`, `Tinycast/Features/Launcher/Service/AppIndex.swift`, `Tinycast/Palette/PaletteCoordinator.swift`)

A row's label is Finder's: a translated name where the bundle has one, else the file name, so `Code.app` shows as Visual Studio Code. The declared bundle name, `CFBundleAlternateNames`, localized names from the system languages plus English, and a Latin transliteration of non-Latin names all match too. Every copy of an app appears; copies share alias, favorite, visibility, ranking and hotkey, and the earliest scope (then the newest version) represents them. (`docs/features/launcher.md`)

Matching aligns the query over each name field. A hit on the first character or a word start scores more than a mid-word hit, gaps cost, and word starts include camel-case and letter-after-digit. Sensitivity (Low, Medium default, High) sets the minimum score relative to query length. Ordering is a chain of tie-breaking rules: an exact alias always wins; near the top come an exact name longer than three characters and terms you picked this entry for before; then alias prefixes, the match score and frecency; last come kind priority (apps beat commands, then quicklinks, then panes) and the name. (`docs/features/launcher.md`)

Learned ranking keeps, per entry, a frecency anchor, last-open time and its three latest distinct search terms in `launcher-ranking.json`. A visit is worth 100 points, and points lose half their value in 10 days; learned terms stop steering after 17 days without use. Hotkeys, fallbacks, Open in Browser and other query-driven rows teach nothing; favorites by ⌘-digit count as a visit but teach no term. Suggestions pick up to five: at most two apps that arrived within five minutes and have not been opened, then frequent entries without a hotkey, then a few built-in commands while history is thin. (`docs/features/launcher.md`, `website/content/docs/launcher/index.md`)

Typing a section's name lists that whole section; from three characters a prefix of the name or one of its words also does, below the ranked Results. Each category pane has a master switch that hides its rows and unregisters their hotkeys; a single row's checkbox, or ⇧⌘H, only hides it from search and leaves its hotkey working. Restart waits up to 5 s for the app to quit and reopens it only if it did. (`website/content/docs/launcher/index.md`, `Tinycast/Features/Launcher/Service/AppLauncher.swift`)

### Hotkeys

Key combinations register through Carbon `RegisterEventHotKey` and need no permission. Bindings are stored per action in preferences as `hotkey.<action>`; per-item ones (apps by bundle id, panes, custom commands and quicklinks by UUID) keep an index so launch can re-register them and prune those whose item was deleted. An app's binding is cleared only when neither the index nor LaunchServices can find the app. (`docs/features/hotkeys.md`)

The app hotkey rule: hide the app if it is frontmost; otherwise open the running copy's bundle, or the default copy, through the same call a Dock click uses, which unhides it and opens a window if it has none; if the bundle cannot be found, unhide and activate the running process. It does not cycle windows. (`Tinycast/Features/Launcher/Service/AppLauncher.swift`)

Recording happens in a non-focusable field; a callout above it shows the prompt, the held modifiers and conflicts. A combination needs ⌘, ⌥, ⌃ or Globe unless the key is F1 to F20. Escape cancels and Delete clears. A chord another Tinycast action holds is refused with that action's name, and the old binding stays. Recording pauses every engine, including when the recorder lives in the Settings process. (`website/content/docs/reference/hotkeys.md`, `docs/features/hotkeys.md`)

If Carbon refuses a registration because another app holds the chord, Tinycast only writes a log line: the binding stays visible and does nothing. Only onboarding checks for enabled macOS shortcuts and other registrations; when Spotlight holds the chord it offers Replace Spotlight, which turns Spotlight's shortcut off through a private call, live and persistently, and turns it back on if the chord is still taken. (`Tinycast/Features/HotKeys/Service/HotKeyCenter.swift`, `docs/features/hotkeys.md`)

Modifier-only bindings (a lone tap or double tap of one sided modifier or Globe) use a listen-only event tap installed only while one is bound; it needs Accessibility but never prompts. A tap is a press of one modifier alone released within 250 ms; a double tap starts within 300 ms of the first release; the action fires on release. The Hyper key (Caps Lock or one sided modifier, None by default, Include Shift on, Quick Press Does Nothing) uses a modifying HID-level tap and remaps Caps Lock to F18 per keyboard; the remap is removed on quit, sleep, lock and user switch. Carbon hotkeys still fire under Secure Input; taps do not. (`docs/features/hotkeys.md`, `website/content/docs/reference/hotkeys.md`)

### Custom commands

A custom command is a saved name plus shell text, off by default, stored as JSON in preferences with a UUID. Only the name is searchable. It runs `/bin/zsh -lc <text>` with `tinycast` as `$0` and up to three argument values as `$1` to `$3`, never spliced into the text; with Load shell environment on it uses `-ilc`. Text starting with `#!` is written to a 0700 temp file and run through its interpreter. Standard input is at end-of-file, the working folder is Run In or home, and `TINYCAST=1` is added to the environment. (`docs/features/custom-commands.md`)

| Setting | Default | Choices |
| --- | --- | --- |
| Enable custom commands | Off | On |
| Show in launcher | On | Off hides the section, hotkeys keep working |
| Needs confirmation (per command) | Off in source for a new command; the user docs say On | On |
| Load shell environment | Off | On, about 65 ms startup instead of 10 ms |
| Show output | Off | On opens the output window before the first byte |
| Show confirmation | Off | On shows the last output line, or "Ran <name>" |

Edge cases: there is no timeout and a command outlives Tinycast quitting; only Stop kills it, by signaling its whole session. Without Show output, stdout is discarded except a 4 KB tail for the success pill, and a failure dialog shows the last 8 KB of stderr; exit 127 with shell environment off adds a hint and an Open Settings button. A missing Run In folder refuses to run. The palette hides before the confirmation, a held hotkey never stacks dialogs, and a hotkey for a command with unfilled required arguments opens root search on that command alone with its first empty field focused. The output window keeps the last 256 KB, renders ANSI color, redraws carriage-return progress in place, shows an unterminated line after 40 ms of quiet, and stops following when scrolled up. Raycast script folders can be imported once. The command text is never logged. (`docs/features/custom-commands.md`, `website/content/docs/launcher/commands.md`)

bip differs: it runs your login shell once at launch with `-ilc` and reuses that environment. Tinycast starts a shell per custom command. Outside custom commands it uses `-ilc` only to locate an AI CLI on `PATH`, with a 5 s watchdog. (`Tinycast/Platform/Processes/ExecutableLocator.swift`)

### Clipboard history

The only feature on by default. A 0.5 s timer compares the general pasteboard's change count. On a change it skips Tinycast's own writes (marked with a private type), copies carrying a concealed, transient or `com.apple.is-sensitive` type, and copies made while an excluded app is frontmost. It then records, in this order: file URLs (Finder also puts the file name as text, so files must be read first), plain text, PNG or TIFF images re-encoded to PNG off the main thread, and finally RTF or HTML up to 256 KB converted to text. (`Tinycast/Features/Clipboard/Service/ClipboardManager.swift`, `docs/features/clipboard.md`)

| Setting | Default | Choices |
| --- | --- | --- |
| Enable Clipboard History | On | Off stops the poller and closes the database; history is kept |
| Keep history for | 3 Months | 1 Day, 1 Week, 1 Month, 3 Months, 6 Months, 1 Year, Forever |
| Default action | Paste | Copy to Clipboard, Paste as Plain Text; Return and the chosen chord swap |
| Excluded Applications | Keychain Access, Passwords | any app list |
| Search text in images and PDFs | Off | On, OCR in a helper process per item |
| Clipboard History and Paste Sequentially hotkeys | None | any |

Limits: text over 32,000 characters is not recorded; at most 32 files per copy; files under `/tmp`, `/var/folders`, `~/Library/Caches` (and the copying app's own container when the copy also has pixels) are not recorded as files. A copy is skipped only if it equals the newest entry, so re-copying older text adds a second row. Pasting or copying an entry from history promotes it to the top, except pins. Pins sit in their own section in pin order, are exempt from retention and Clear history, and unpinning makes the entry newest. Links, emails and colors are derived from text at display time, never stored. (`Tinycast/Features/Clipboard/Model/ClipboardStore.swift`, `website/content/docs/features/clipboard.md`)

Paste writes the entry, activates the previous app, waits 80 ms, checks that the pasteboard is unchanged and that app is frontmost, then posts ⌘V to that process; Paste and Keep Window Open posts without activating after 50 ms. Both need Accessibility. An image pastes as PNG plus a file URL, so a terminal receives the path. Paste Sequentially walks a frozen list newest first, resets after a new copy or one minute, and ends with "Nothing left to paste". Copies made from menu-bar helpers such as the Passwords menu are still recorded, because the source app is guessed from the frontmost app. (`Tinycast/Features/Clipboard/Service/Paster.swift`, `docs/features/clipboard.md`, `docs/not-planned.md`)

Storage is `clipboard.sqlite3` with a trigram FTS5 index and PNG files beside it in Application Support. The newest 1,000 rows plus all pins live in memory; queries under three characters search only those. Search stops at 200 matches, counted before the type filter applies. An unopenable database is deleted and recreated. Tinycast does not check or request macOS's pasteboard privacy setting. (`docs/features/clipboard.md`)

### File search

Off by default; off means no index on disk. It needs Full Disk Access, which it checks by opening a protected file and never requests. Scopes default to `~`, an empty list indexes nothing, and other volumes and mount points are never entered. Ignore patterns skip a folder and all below it: a plain word or glob matches any path component, a pattern with `/` or a leading `~/` matches the whole path, case-insensitively. Built-in rules cover build and dependency folders, the Photos library, the Trash, common caches and the busiest `~/Library` subfolders; they are compiled in and the user's removals are stored. Hidden files are indexed only with Include hidden files on (off). (`docs/features/file-search.md`, `website/content/docs/features/file-search.md`)

| Setting | Default | Choices |
| --- | --- | --- |
| Enable File Search | Off | On |
| Show in launcher | Off | On adds up to 5 file rows from 3 characters |
| Search Scopes | `~` | folders |
| Include hidden files | Off | On |
| Ignore Patterns | built-in rules | add, remove, Restore Defaults |

A helper process crawls with eight workers and writes a memory-mapped `FileIndex/index.bin`; the app maps it and runs the watcher. FSEvents run from the event id saved in the index, so a launch replays what changed while Tinycast was not running, with 1 s latency; each event relists one folder and diffs it. A background rebuild starts when event history is lost, a root folder moves, or over 100,000 changes are waiting; scope or pattern edits rebuild after 1 s, and the old index serves until the new one maps. Every term must be a substring of the name; results are capped at 200; exact names, then prefixes and word starts lead, home files beat hidden paths, `~/Library` and bundle contents. Multi-word queries also match through folder names, listed after name hits. Empty query shows Recent: the 20 newest files under home. A query shaped like a path is checked on disk and listed first. Cloud files are never downloaded. (`docs/features/file-search.md`)

### Calculator and conversions

The calculator answers on a card at the top of root search; there is no mode. Single words show no card except today, tomorrow, yesterday, now and time. While an expression ends in an operator the last answer stays. A real mistake (incompatible units) shows an error; anything incomplete shows nothing. Enter copies and records to history; ⌘↵ puts the answer in the field to chain; dates, clocks and booleans cannot be chained. The engine computes in `Double`. (`website/content/docs/features/calculator.md`, `docs/features/calculator.md`)

The engine is one package that reads neither the clock nor the network. Its caller passes in the current time and a calendar, which carries the home time zone, plus the rate table, the Mac's region currency and the number format. A single plain word answers nothing, a leading "what is", "how much is" or "calculate" and a trailing question mark are dropped, and text in quotes goes to a small text grammar (length, case, first characters). After that the engine tries these kinds of phrase in order, and the first that answers wins:

1. Date facts: week number, day of the year, age from a birth date, days left in a year.
2. Date and time phrases: the time until a clock time or a date, a date plus or minus a span.
3. Time zones: the time in a city, or a clock time moved from one city to another. Science lookups (constants, molar mass) follow, only when an anchor word is present.
4. Worded conversions ("convert … into …", "how many … in a …") and amounts split between people, both rewritten into plain form.
5. Number bases, then other number forms: scientific, degrees with minutes and seconds, hours with minutes and seconds.
6. Arithmetic on typed quantities: mixed units, mixed currencies, compound units such as a speed.
7. Explicit unit conversion, then currency conversion, then a bare quantity shown in its usual counterpart.
8. Percent, ratio and list phrases, then rounding and fractions.
9. The rarer grammars: compound growth and loans, steady change, spoken math (primes, choose, proportions), statistics on a list, rates over time, cooking ingredients between weight and volume, pixels against physical size, musical pitch.

When nothing answers, each bracketed part that has an answer of its own is replaced by that answer and the query is tried again.

The [public calculator guide](https://tinycast.dev/docs/features/calculator) distinguishes a tip from the total: `15% tip on 42` gives 6.3, while `15% on 42` gives 48.3. Splitting divides the completed amount, keeping its currency. It accepts `split 4`, `between 4` and `among 4 friends`. Speed and pace convert both ways. The guide measures time left in a year from tomorrow and converts pitches in either direction, with A4 at 440 Hz. It does not document inline translation in calculator queries.

Arithmetic is one precedence parser over `Double` values that carry a unit or a currency. A literal or a step that overflows is rejected and shows no card. An answer shows at most ten significant digits, with trailing zeros dropped and thousands grouped. A whole number up to 2^53 shows in full, and anything larger shows in exponent form. Rounding for display never feeds a later step. Inside the engine numbers are always in English form: the query is rewritten from the region's format first, the answer is rewritten back only for display, and history stores the English form. The card has the expression on the left and the answer on the right, with optional name pills for the source and target. (`docs/features/calculator.md`, `Packages/CalculatorEngine/`)

| Setting | Default | Choices |
| --- | --- | --- |
| Number format | System (Language & Region) | English; with a decimal comma, `;` separates arguments, and an ambiguous number shows no card |

Rates come from `tinycast.dev/api/v1/currencies` and `/currencies/crypto`, fetched together over a cache-less session and stored at `~/Library/Caches/<bundle id>/currency-rates.json`. The table refreshes 24 h after its saved fetch time, so a relaunch with a fresh table makes no request. Crypto is best effort: a run without it answers for the session, is not saved, and retries after 30 minutes. Offline, the last table answers; with none the card says so. A money card shows the table's age and a refresh button. A bare amount converts to the Mac's region currency; an amount already in that currency converts to USD, or to EUR when the region currency is USD. Location is never asked. Money shows two decimals, or four significant digits under a cent, never in exponent form. Workdays are 8-hour units and no calendar is read. History keeps 200 entries in `calculator-history.json`, skipping a repeat of the newest. (`docs/features/calculator.md`, `Tinycast/Features/Calculator/`)

### System Settings panes

Panes are read from the `.appex` bundles in `/System/Library/ExtensionKit/Extensions`, named in the system language with English kept as an alternate, and opened with `x-apple.systempreferences:<bundle id>`. They are a launcher section right after Applications, with a master switch, per-row checkbox, hotkey and alias. (`Tinycast/Features/Launcher/Service/SettingsPaneScanner.swift`, `Tinycast/Features/Launcher/Service/AppLauncher.swift`, `website/content/docs/launcher/system-settings.md`)

### System actions

A fixed catalog of 32 actions in session, media, volume, desktop, files, Bluetooth and microphone groups, each searchable and bindable. Restart, Shut Down, Log Out, Empty Trash and Quit All Applications confirm first, from a hotkey too; Empty Trash follows Finder's own warning preference and asks Finder for the item count first. Restart and Shut Down honor "Reopen windows when logging back in". Lock Screen uses a private call rather than synthesizing ⌃⌘Q, because the hotkey's held modifiers would merge into it. Volume Up and Down move one step on a 5% grid from the nearest line. Invisible effects report in a pill, and "nothing to do" (empty Trash, no disks) is reported as such, not as an error. Quit All leaves Finder and Tinycast running. With the palette closed, actions target the actually frontmost app. Automation, Accessibility and Bluetooth are asked for at first use. (`docs/features/launcher.md`, `website/content/docs/launcher/system-actions.md`)

### Quicklinks

Off by default. A quicklink has a name, a link with placeholders, an optional Open With app, an icon, pin and Show in root search. The link's shape decides its kind: path, web, network share, app deep link, or bare domain (gets `https://`). Placeholders are argument (optionally named, or with a list of options), selection, clipboard and date; values are URL-encoded except in file paths, unless marked raw. Arguments fill inline beside the search field; Return on a missing required one focuses it. A quicklink with an argument also appears as a "Use … with" fallback. A link using the selection refuses to open when nothing is selected. A deleted Open With app shows a message with Open with Default rather than switching apps. Storage is `quicklinks.sqlite3`; if it cannot be opened Tinycast reports it and never deletes it. Import skips duplicates by name or link. (`website/content/docs/launcher/quicklinks.md`, `docs/features/launcher.md`)

| Setting | Default | Choices |
| --- | --- | --- |
| Enable quicklinks | Off | On |
| Show in launcher | On | Off |
| Open in a new window | Off | On (Safari ignores it) |
| Pass selected text as argument | Off | On, from the quicklink's own hotkey only |
| Confirm before deleting | On | Off |

### Emoji picker

On by default; Enable Emoji Search turns it off and pauses its hotkey. Search matches CLDR names and keywords in English plus the system's other languages among eight shipped packs; every word of a query must start a word; `:+1:` style colons are stripped; the top 100 used glyphs break ties. The grid shows Pinned (`emoji-pinned.json`), Frequently Used (up to two rows), then categories. Zoom changes columns for the session only; Column Count (8) is the default. Skin tone defaults to Default and applies on paste. Paste needs Accessibility. (`docs/features/emoji.md`, `website/content/docs/features/emoji.md`)

### Deep links

`tinycast://` opens the launcher; `search?fallbackText=` types text; `command/<slug>`, `system-action/<id>`, `quicklink/<uuid>`, `custom-command/<uuid>`, `snippet/<path>`, `settings/<tab>` and others run what a hotkey would, toggling the same way. Inputs are `fallbackText`, `arguments` (JSON object by name or list by order) and `context` (fills an editor; nothing saves until Save, and a list asks before adding). A link from outside that carries input or acts outside Tinycast asks first: Cancel (Return), Run Once, Always Allow for that command with that exact input. Allowances live in Settings → General → Deeplinks and never go into backups or the settings file. No link exists for Quit, Run Shell Command or Open in Browser. A link that launches the app waits until startup finishes. Malformed or oversized input runs nothing. (`docs/features/deeplinks.md`, `website/content/docs/reference/deeplinks.md`)

### Launcher widgets

One optional 64 pt row above the results while the query is empty; the first typed character removes it. Up to four of eleven built-in cards, widths in twelfths (12, 6+6, 4+8, 3+9, 4+4+4, 3+3+6, 3+3+3+3). ↑ from the first result or from compact Search selects the row; ←/→ move; ↓ returns. Work runs only while the row is visible: graphs sample after 350 ms then about once a second, keep 61 samples, and stop on hide, typing or sleep; Now Playing polls every 3 s through a bundled JXA script reading MediaRemote; Notes refresh every 30 s. Weather asks MET Norway, giving it a position with three decimals, caches at least 3 h, retries after 5 min, and expires readings after 6 h. World Clocks allow up to 12 zones. Flight Tracker queries `tinycast.dev` every 30 s while visible. (`docs/features/widgets.md`, `website/content/docs/launcher/widgets.md`)

### AI usage

Claude's limits come from running the installed `claude` CLI with stream-json input and output and sending one `get_usage` control request, which uses up no turn. ChatGPT's come from `account/rateLimits/read` on a `codex app-server` that Tinycast starts and stops for each poll. Tinycast never reads either tool's credentials. Polling runs every 3 minutes, on menu open (at most once per provider per 30 s), on wake, and stops during sleep; nothing is cached on disk. When a read fails, the previous numbers stay, labeled "Couldn't refresh"; after 15 minutes their age appears too. The two warning levels are 80% and 95%; Usage alerts (on) show a HUD when a window crosses one, and the menu bar gauge (off) follows the fullest window. A visible AI Usage widget polls even with the menu bar gauge off. CLIs are located by asking the login shell with `-ilc`, then by well-known install folders. (`docs/features/ai.md`, `Tinycast/Features/AI/PlanUsage/Model/PlanUsage+Claude.swift`, `Tinycast/Features/AI/Providers/Installed/Service/InstalledAIManager.swift`, `Tinycast/Platform/Processes/ExecutableLocator.swift`)

### Settings window and settings file

Settings is a resizable window whose search field also finds settings by related words (`caps lock` finds Hyper Key). Panes: General, Launcher (Applications, System Settings, System Actions, Commands, Quicklinks, Apple Shortcuts, Fallbacks, Widgets), Features, Advanced. Most launcher rows carry a checkbox, a hotkey recorder and an alias field; aliases are edited only here. Every feature except Clipboard and Emoji is off by default. (`website/content/docs/reference/settings.md`)

The settings file is an opt-in mirror (off) at `~/.config/tinycast/settings.json`; `$XDG_CONFIG_HOME` is ignored, and a symlinked file is written through and kept linked. Preferences stay the store. App changes save 300 ms later and only if the whole render changed; file edits reload 150 ms after the last event from watchers on both the file and its folder, so save-by-rename works. Strict JSON with no comments, because the app rewrites it. A bad value keeps the current one, unknown keys are skipped with a report, a file that does not parse changes nothing, and problems show in a pill with a count. Hotkeys are spelled like `ctrl+option+left`, `hyper+k`, `double-tap cmd`. An app record for an app not installed on this Mac is kept and applied when it appears. Consent flags, content (notes, snippets, commands, quicklinks), palette position and content hotkeys never enter the file. (`docs/features/settings-file.md`)

## Under the hood

Processes: the main app owns every engine. Settings is the same executable started with `--role=settings` while its window is open, so its memory goes when it closes; it sends edits to the main app, which owns all writes, and exits 1 s after close if the main app stalls. Short-lived helpers do the file crawl (`FileIndexHelper`) and clipboard OCR and thumbnails (`ClipboardTextHelper`, one per item, 10 s deadline). Extensions run in their own processes. The reason given for helpers is that on macOS 27 freed small allocations stay dirty in a long-lived process. (`docs/architecture.md`)

| Data | Location and format |
| --- | --- |
| Preferences, hotkeys, custom commands | UserDefaults of `com.abueammar.tinycast`; hotkeys as JSON strings under `hotkey.<action>` |
| Clipboard | `~/Library/Application Support/<bundle id>/clipboard.sqlite3` (FTS5 trigram), `images/` PNGs, `images/.thumbnails/` |
| Ranking, calculator history, emoji pins | `launcher-ranking.json`, `calculator-history.json`, `emoji-pinned.json` in Application Support |
| Quicklinks | `quicklinks.sqlite3` in Application Support |
| File index | `Application Support/<bundle id>/FileIndex/index.bin`, about 9 bytes an entry, with every distinct name stored one time |
| Exchange rates | `~/Library/Caches/<bundle id>/currency-rates.json` |
| Settings mirror | `~/.config/tinycast/settings.json` (Dev channel uses `tinycast-dev`) |

| Timer | Interval |
| --- | --- |
| Clipboard poll | 0.5 s |
| Modifier tap and Hyper key health check | 1 s |
| FSEvents latency | 1 s; count and Recent redraw at most once a second |
| Exchange rates | 24 h from last save; crypto retry 30 min |
| AI usage | 3 min; at most once per 30 s on demand |
| Widget sampling | about 1 s, only while visible |
| Settings file | save 300 ms after change, reload 150 ms after event |

Permissions are asked when a feature first needs them, never at launch. Accessibility (paste, emoji paste, ⌘Escape, modifier-only hotkeys, Hyper key, media actions, selection reading) is checked, and only choosing a Hyper key prompts. On macOS 27.0 to 27.2 System Settings calls it "Device Control and Data Access", and from 27.3 "System & App Protection Override". From 27.3 the grant can also cover chosen apps only: Tinycast then shows "Selected apps" instead of "Granted" and checks the target app before it pastes. (`Tinycast/Platform/Permissions/Permissions.swift`, `docs/features/launcher.md`) Full Disk Access is checked and never requested. Automation and Bluetooth prompt on first use of the action. Tinycast never needs Screen Recording, Location or Input Monitoring. (`website/content/docs/permissions.md`)

Launch: the delegate calls one boot routine that loads preferences and stores, loads hotkey bindings, then starts engines and registers hotkeys; the app index scans at once. Deep links that arrive during launch queue until wiring finishes. Launch at login uses `SMAppService.mainApp` and is off by default, so nothing restarts Tinycast after a crash. The Settings mirror applies after the first app scan. Quit removes the Caps Lock remap and flushes a pending settings-file save; running custom commands keep running. After a crash the Caps Lock remap stays until the next launch removes it, and a `#!` temp file may be left in the temp folder. (`docs/architecture.md`, `Tinycast/Platform/LaunchAtLogin.swift`, `docs/features/hotkeys.md`, `docs/features/custom-commands.md`)

## Left out of bip

Per DESIGN.md's table, these Tinycast features are not planned or come later:

- AI Chat, Quick AI and the Tab hop into it: not planned.
- AI Quick Actions on selected text: not planned.
- Dictation: not planned.
- MCP servers: not planned.
- iCloud Sync: not planned.
- Raycast import, including script and quicklink import: not planned.
- Snippet expansion while typing: after M4, needs Accessibility.
- Window management, layouts and rooms: after M4.
- Menu bar search and window switching by search: after M4.
- Modifier-only hotkeys, double taps and the Hyper key: after M4.
- Notes, Calendar and the meeting join card, Camera, Define Word, Apple Shortcuts: extensions if wanted.
- App uninstaller, color card and Flight Tracker: not mentioned in DESIGN.md.

## Not verified

- `docs/ui.md` says the palette sits 8% above the screen's center; the source places the top edge 18% of the visible height down. This file uses the source.
- The user docs say file search indexes hidden files; the internal docs and source say Include hidden files is off by default. This file uses the source.
- The user docs say a custom command's Needs confirmation is on by default; the editor and the stored model default it to off (`Tinycast/Features/CustomCommands/UI/CustomCommandEditorSession.swift`). Not checked in a running app.
- The user docs say Volume Down from 37% goes to 35%; the source rounds to the nearest 5% line first, so it goes to 30%.
- The user docs say bundle identifiers match as typed; the internal docs rule out both bundle identifiers and executable names. Not checked in source.
- Which display Tinycast's confirmation dialogs appear on, and their vertical position, was not read.
- Whether the 0.5 s pasteboard poll triggers macOS 27's pasteboard privacy alert was not tested; Tinycast has no code for it.
- The exact private call Lock Screen and Toggle Bluetooth use was not read; the docs say they are resolved at run time.
- The deep-link input size limit was not looked up.
