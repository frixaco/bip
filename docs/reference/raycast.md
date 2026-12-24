# Raycast

Raycast is a proprietary launcher for macOS and Windows. This file describes Raycast v2, a rewrite that runs on both systems and reached version 2.18 on 2026-12-18 on each of them, as documented in Raycast's manual, developer docs, changelog and engineering blog, all read on 2026-12-22. It covers documented behavior only: Raycast is closed source and was not installed or run for this file, so anything the documents leave out is marked "not documented" or listed under [Not verified](#not-verified). Where a fact applies to v1 or to one platform only, the text says so. ([changelog macOS][cl-mac], [changelog Windows][cl-win], [new in v2][v2])

## Where things are

| Surface | What opens it | Display and position | Size | Contents, top to bottom | What closes it, and where focus goes |
| --- | --- | --- | --- | --- | --- |
| Main window, Root Search | The Raycast hotkey, or a quicklink or deeplink to `raycast://` | A setting picks the screen: Screen containing mouse, Screen with active window, or Primary screen. The default and the position on screen are not documented. On macOS a second setting decides whether a window open on another Space moves to the current Space or Raycast switches to that Space. ([settings][settings]) | Not documented. Interface Size (Default, Large, Larger) scales the windows and everything in them. ([settings][settings]) | Search bar with a placeholder that names what you can search, then the widget row (search empty only), Favorites, then results grouped in sections. Empty search also shows today's calendar events and recently used files. Fallback commands sit at the bottom when nothing matches. ([search bar][search-bar], [widgets][widgets], [settings][settings]) | Esc clears the text, then closes when the text is empty. ⌘W/Ctrl W closes it. The window goes back to Root Search after the Pop to Root delay. A HUD also closes it. ([search bar][search-bar], [shortcuts][shortcuts], [HUD][hud]) |
| Main window, Compact Mode | Settings → General → Appearance → Window Mode | Same as above | Only the search bar while the text is empty | Search bar, widgets under it, favorites as icons if "Show Favorites in Compact Mode" is on. Results expand when you type or open the action panel. ([search bar][search-bar], [settings][settings]) | Collapses again when it loses focus ([search bar][search-bar]) |
| Command view: List, Grid, Detail, Form | Running a `view` command from Root Search, an alias, a hotkey, a deeplink, or a fallback | Inside the main window | Inside the main window | Search bar with an optional dropdown on its right (⌘P), a loading indicator at the top, the items, an optional detail pane on the right of a List, and a bottom bar with the command icon on the left and the action panel on the right ([list][list], [UI][ui], [terminology][terms], [CLI][cli]) | Esc pops one view off the stack. Backspace in an empty search bar also goes back. Unloading happens when the view stack pops to root. ([navigation][nav], [search bar][search-bar], [lifecycle][lifecycle]) |
| Action panel | ⌘K/Ctrl K on the selected item; Enter on some items | Opens from the bottom right of the main window. v2 draws it as a native overlay window over the web view. ([terminology][terms], [tech blog][tech]) | Not documented | "Search for actions…" field, the primary action, then sections (Favorites, Configure, Deeplink, Manage, then the extension's own). Typing flattens all sections into one list. Submenus and inline views, such as the hotkey recorder, open inside it. ([action panel][action-panel]) | Esc closes it or leaves a submenu; ⌘K toggles it ([action panel][action-panel], [shortcuts][shortcuts]) |
| Command arguments | Selecting a command that has arguments, or typing its alias and a space | Inline in the search bar | Up to 3 fields | Text, password or dropdown fields; ← and → move between them ([search bar][search-bar], [arguments][args]) | Enter runs the command |
| HUD | `showHUD`, silent script commands, copy actions | "A compact message at the bottom of the screen" | Not documented | A title, and since 2.18 up to two actions (one shows as a button, two as a menu) ([HUD][hud], [changelog 2.18][cl-218]) | Disappears by itself; since 2.9 it can be dismissed. Showing it closes the main window. ([HUD][hud], [changelog 2.9][cl-29]) |
| Toast | `showToast`, errors, script failures | Inside the main window; when the window is closed it falls back to a HUD | Not documented | Style (animated, success, failure), title, message, up to two actions shown on hover ([toast][toast]) | Disappears by itself, or `hide()` |
| Alert | `confirmAlert`, destructive actions, deeplink launches | Not documented | Not documented | Icon, title, message, primary and dismiss actions, optional "Do not show this message again" ([alert][alert], [deeplinks][deeplinks]) | Either button |
| Settings window | ⌘,/Ctrl ,, "Settings" in Root Search, Configure Command | A separate native window, not a panel in the launcher ([tech blog][tech]) | Not documented | Sidebar with Account at the top left. Tabs include General, Launcher, Shortcuts, Keyboard, Advanced, AI and Applications, with one entry per extension below Applications. ⌘F searches all settings. ([settings][settings]) | Esc, when "Escape Key Closes Window" is on (default on) ([settings][settings]) |
| Widget row | Opening Raycast with an empty search bar and at least one widget added | Top of Root Search, above results | One row of up to 4 cards, layouts fixed per count | Cards; ↑ from the first result selects the row ([widgets][widgets]) | Typing hides the row ([widgets][widgets]) |
| Menu bar extra (macOS only) | A `menu-bar` command run once | The macOS menu bar; macOS decides whether it fits | Native menu | Icon or title, then items, submenus and sections ([menu bar][menubar]) | The command returns `null` to remove it |
| Dictation Pill | The Dictation hotkey | "Above your current app"; exact place not documented | Not documented | Live waveform and timer ([dictation][dictation]) | The hotkey again accepts, Esc cancels; text pastes into the active app |
| System tray icon (Windows) | Shown while Show in System Tray is on ([cloud sync][sync]) | Windows tray | Native menu | Right-click menu with Quit; the macOS menu bar icon offers Settings, Check for Updates and Quit ([settings][settings], [troubleshooting][trouble]) | Not documented |

## Keys

| Context | Action | macOS | Windows |
| --- | --- | --- | --- |
| Global | Open Raycast | ⌥Space by default; ⌘Space after you turn off Spotlight's shortcut | The Win key on a fresh install ([settings][settings]) |
| Global | Hyper Key | Caps Lock, a function key or one side of a modifier sends ⌃⌥⌘ (optionally with ⇧) | Sends Win Ctrl Alt ([hyper key][hyper]) |
| Root Search | Run primary / secondary action | Enter / ⌘Enter | Enter / Ctrl Enter ([search bar][search-bar]) |
| Root Search | Action panel | ⌘K | Ctrl K |
| Root Search | Clear text, then close | Esc | Esc |
| Root Search | Back (empty search) | Backspace | Backspace |
| Root Search | Pop to Root | ⌘Esc | ⇧Esc ([shortcuts][shortcuts]); see Not verified |
| Root Search | Close window | ⌘W | Ctrl W |
| Root Search | Next / previous section | ⌘↓ / ⌘↑ | Ctrl ↓ / Ctrl ↑ |
| Root Search | Next / previous page | ⌥↓ / ⌥↑ | Alt ↓ / Alt ↑ |
| Root Search | Search history (at top or bottom of list) | ↑ / ↓ | ↑ / ↓ ([shortcuts][shortcuts]) |
| Root Search | Parent directory of a file result | ⇧Tab | ⇧Tab ([search bar][search-bar]) |
| Root Search | Quick AI | Tab | Tab ([quickstart][quickstart]) |
| Root Search | Add to Favorites | ⌘F | Ctrl F ([shortcuts][shortcuts], [action panel][action-panel]) |
| Root Search | Configure Command | ⇧⌘, | Ctrl Shift , ([action panel][action-panel], [aliases][aliases]) |
| Root Search | Move fallback up / down | ⌥⌘↑ / ⌥⌘↓ | not documented ([settings][settings]) |
| Any list | Down / up (Emacs, on by default) | ⌃N / ⌃P | Ctrl N / Ctrl P ([shortcuts][shortcuts]) |
| Action panel | Secondary / tertiary action | ⌘Enter / ⌥Enter | Ctrl Enter / Ctrl Shift Enter ([shortcuts][shortcuts]) |
| Form | Submit; next / previous field | ⌘Enter; Tab / ⇧Tab | Ctrl Enter; Tab / Shift Tab ([shortcuts][shortcuts]) |
| Extension views | Search bar dropdown | ⌘P | Ctrl P ([list][list], [clipboard][clipboard]) |
| Raycast open | Settings | ⌘, | Ctrl , ([settings][settings]) |

An extension's first action gets Enter and its second gets ⌘Enter in List, Grid and Detail; in a Form they get ⌘Enter and ⌘⇧Enter. A custom shortcut on those two still works but is not shown. ([action panel API][ap-api])

## Features

### Root search, ranking and favorites

Root Search matches apps, commands, files, quicklinks, scripts, settings panes, calendar events, calculator answers, URLs and colors in one list. A typed domain without a scheme is treated as `https://`. On macOS, apps also match their alternate names and Spotlight keywords (`iCal` finds Calendar). On Windows the list includes every Windows setting and Control Panel task. ([search bar][search-bar])

Ranking runs in this order: exact alias match, alias prefix match, fuzzy title score, subtitle and keyword matches, then frecency. Frecency is learned per query, so the item you pick for `cal` rises for `cal`. Reset Ranking clears the learned frecency and search terms for one item. Since 2.14 an app no longer matches through scattered letters in its bundle ID or path. ([search bar][search-bar], [action panel][action-panel], [changelog 2.14][cl-214])

Favorites sit in their own section above all results while the search bar is empty. They are reordered from the action panel. ([search bar][search-bar])

| Setting | Default | Choices |
| --- | --- | --- |
| Root Search Sensitivity | Medium | Low (more results), Medium, High (fewer, closer) |
| Pop to Root Search | not documented | Immediately, up to 180 seconds after the window closes |
| Escape Key Behavior | not documented | Navigate back or close window; Close window and pop to root |
| Customize Search | not documented | Files; Contacts (macOS) |
| Auto-switch Input Source | None | any installed input source, restored on close |
| Navigation Bindings | Emacs | Emacs, Vim |
| Page Navigation Keys | not documented | Square Brackets, Arrow Keys |

Sources: [search bar][search-bar], [settings][settings], [shortcuts][shortcuts].

Pop to Root applies after the window closes, not while it is open. An extension can override it per close with `PopToRootType.Immediate` or `Suspended`, for example to let the user return to a view after visiting another app. A view command is unloaded from memory once the stack pops to root. ([settings][settings], [window API][wsb], [lifecycle][lifecycle])

### Aliases

An alias is lowercase letters, digits and spaces, saved in lowercase. It never matches fuzzily: the full alias puts the command first, and a prefix of it boosts the command less. An alias followed by a space moves focus into the command's first argument. Changes apply at once. ([aliases][aliases])

### Fallback commands

When a query matches nothing, the fallback commands appear at the bottom of the results and receive the typed text. You choose and order them in Settings → Launcher, or from the action panel (Add to Fallbacks, Move Up in Fallbacks). If a command is both a favorite and a fallback, the move shortcuts reorder favorites. Quick AI, Ask File Search and any script command whose first argument is text can be fallbacks. An extension receives the text as `fallbackText`. ([settings][settings], [script commands][scripts], [file search][file-search], [lifecycle][lifecycle])

### Action panel

Enter runs the first action. ⌘K lists all of them, each with its shortcut on the right. Root Search items share Add to Favorites, Configure Command (Set Hotkey, Set Alias, Open Command Settings), Copy Deeplink, Disable Command and Reset Ranking. Extensions can add sections, submenus and destructive actions. ([action panel][action-panel])

What each kind of item adds on macOS. An action without a key has none in the manual:

| Item | Actions |
| --- | --- |
| App ([applications][apps]) | Show in Finder ⌘Enter, Show Info ⇧⌘I, Show Package Contents ⌥⌘I, Copy Path ⌥⌘C, Copy Name ⌃⌘C, Copy Bundle Identifier ⇧⌘C, Hide ⇧⌘H, Quit ⌃⇧Q, Force Quit ⌃⌥⇧Q, Restart ⌘R, Auto Quit, Uninstall |
| File ([file search][file-search]) | Show Details, Quick Look, Open in Terminal (folders), Save as Quicklink, Save as Duplicate, Share, Send to AI, Toggle Hidden Files, Index Files |
| Clipboard entry ([clipboard history][clip]) | Copy ⌘Enter, Paste as Plain Text, Paste as PNG, Share, Copy Text from Image, Copy Text from QR Code, Send to AI Chat, Edit Content, Save as Snippet, Rename ⌘E, Pin ⌘., Delete, Delete Entries by time window, Delete All |
| Answer ([calculator][calc]) | Paste ⌘Enter, Copy unformatted ⌥⌘C, Copy question and answer ⌥⇧⌘C, Show History, Put Answer in Search Bar, Swap Units, Refresh Currencies |
| Quicklink ([quicklinks][ql]) | Open With, Edit, Duplicate, Pin, Copy Name or Link, Hide in Root Search, Create, Move, Delete |
| Emoji ([emoji][emoji]) | Copy ⌘Enter, Paste and Keep Window Open ⇧⌘Enter, Paste with Skin Tone ⌥⌘V, Copy with Skin Tone ⌥⌘C, Copy Unicode ⌥⇧⌘C, Pin ⌘., Custom Keywords ⌘E |

The shortcuts page also lists keys that hold across item types: Open ⌘O, Reveal in Finder ⇧⌘O, Open With ⌥⌘O, Quick Look ⌘Y, Edit ⌘E, Info ⌘I, Duplicate ⌘D, Pin ⌘., Show Hidden Items ⇧⌘., Delete ⌃X. For a clipboard entry the clipboard page gives ⌘X for Delete and ⇧⌘X for both Delete Entries and Delete All. ([shortcuts][shortcuts], [clipboard history][clip])

### Hotkeys and the Hyper Key

Any command, app, quicklink or script can get a global hotkey from the action panel or Settings → Shortcuts. The recorder saves about 1.5 seconds after a valid combination, or at once on Enter. It refuses the Raycast hotkey, warns about a hotkey owned by another command and lets you overwrite it, which removes the old one. Since 2.15 it also warns when another app uses the combination. ([aliases][aliases], [changelog 2.15][cl-215])

Accepted forms: modifiers plus a key; several modifiers alone (⌥⌘); one modifier tapped alone, with left and right kept apart; a double tap (⌘⌘); both sides of one modifier held together (macOS); `fn`/globe alone (macOS, after setting the globe key to Do Nothing); F13 to F18 alone on an extended keyboard (macOS); the Win key alone (Windows). A single ⌥ tap and an ⌥⌥ double tap are flagged as a conflict, because one fires while the other waits. User hotkeys record the physical key by default and can be switched to the character per key; built-in shortcuts always use the character. ([aliases][aliases])

App hotkeys default to Toggle Visibility: bring the app forward, or hide it when it is already in front (on Windows it is minimized). The other choice is Always Show. ([applications][apps])

The Hyper Key remaps Caps Lock, F1 to F12 or one side of a modifier. Quick Press decides what a lone tap of Caps Lock or a function key does: nothing, the original key, or Escape. On macOS, Secure Input blocks the Hyper Key unless Secure Input Compatibility is on, which reserves Right Control; when blocked, Raycast shows a "Hyper Key unavailable" HUD. Each connected keyboard is remapped separately, and a keyboard shared over Universal Control is skipped. ([hyper key][hyper])

On macOS, Raycast says no hotkey can register without its Accessibility permission (named System & App Protection Override from macOS 27.3). On Windows, Ctrl Esc and many Win combinations are reserved, Game Mode pauses all hotkeys, including the Raycast hotkey, while a game is in front, and "Run Accessibility Helper Elevated" runs the input helper with admin rights for apps where hotkeys, snippet expansion or copying selected text otherwise fail. bip differs: it registers hotkeys through Carbon with no permission, and leaves modifier-only keys, double taps and the Hyper Key until after M4. ([troubleshooting][trouble], [games][games], [settings][settings])

### Script commands

A script command is a file in a folder you add under Settings → Script Commands → Add Script Directory. Raycast reads the `@raycast.*` comment header, written with `#` or `//`, and picks up header edits without a restart. Files with `.template.` in the name are ignored. ([script commands][scripts], [script-commands repo][sc-repo])

| Header | Required | Meaning |
| --- | --- | --- |
| `schemaVersion` | yes | only `1` exists |
| `title` | yes | name in Root Search |
| `mode` | yes | `fullOutput`, `compact`, `silent`, `inline` |
| `packageName` | no | subtitle; defaults to the folder name |
| `icon`, `iconDark` | no | emoji, path or https URL |
| `currentDirectoryPath` | no | working directory; default is the script's folder |
| `needsConfirmation` | no | confirm before running; default `false` |
| `refreshTime` | for `inline` | `10s` minimum |
| `argument1` to `argument3` | no | JSON: `type` (text, password, dropdown), `placeholder`, `optional`, `percentEncoded`, `data` |
| `platform` | no | `macos` (default) or `windows` |

Sources: [script-commands repo][sc-repo], [arguments][sc-args].

| Mode | Output shown |
| --- | --- |
| `fullOutput` | all of stdout in its own view, ANSI colors kept |
| `compact` | last line in a toast |
| `silent` | window closes, last line in a HUD |
| `inline` | first line inside the Root Search row, refreshed every `refreshTime`; without `refreshTime` it behaves as `compact` |

Source: [output modes][sc-modes].

A non-zero exit shows a failure toast, and for `inline` and `compact` the last line becomes the error text. Only the first 10 inline scripts refresh by themselves. Scripts that stream a lot of partial output work only in `fullOutput`. Scripts run in a non-login shell with `/usr/local/bin` added to `PATH`; add `-l` to the shebang for a login shell. On macOS `LANG` follows the system locale, and permission prompts name Raycast, because Raycast is the process that runs the script. On Windows the interpreter comes from `PATH`. ([script-commands repo][sc-repo], [output modes][sc-modes], [script commands][scripts])

bip differs: its header is `# bip.title` with modes `silent`, `hud` and `output`, and a script runs without bip's macOS permissions unless it sets `bip.inherit_permissions`.

### Clipboard history

Clipboard History is a command, not a separate window. Enter pastes into the active app and ⌘Enter copies. ⌘P filters by Text, Images, Files, Links, Emails or Colors. Actions include Paste as Plain Text, Pin (⌘.), Rename (⌘E), Delete (⌃X), Delete Entries… by time window (last 5, 15 or 30 minutes, 1 or 24 hours), OCR and QR text extraction, and Save as Snippet. ([clipboard history][clip])

v2 stores every format the source offered and can paste any of them. Several files copied at once become one entry. v2 detects changes directly, where v1 polled every 0.75 seconds and missed fast consecutive copies. Clipboard changes from apps in Disabled Applications are not recorded, and since 2.17 Raycast does not read those apps' clipboard at all. An extension can copy with `concealed: true` to stay out of history. ([new in v2][v2], [clipboard history][clip], [changelog 2.17][cl-217], [clipboard API][clip-api])

| Setting | Default | Choices |
| --- | --- | --- |
| Keep history for | not documented | 1 Day, 1 Week, 1 Month, 3 Months; 6 Months, 1 Year, Unlimited with Pro |
| Primary Action | Paste to Active App | Paste to Active App, Copy to Clipboard |
| Prefer pasting as plain text | not documented | on, off |
| Update history after action | not documented | moves a used entry to the top |
| Disabled Applications | Passwords, Keychain Access | any apps |
| Text Recognition mode | not documented | Fast, Accurate |
| Save Universal Clipboard items immediately (macOS) | off | on, off; never synced |
| Paste Sequentially timeout | 1 minute | 30 seconds, 1 minute, 3 minutes |
| Add a new line after pasting text | on | on, off |

Source: [clipboard history][clip].

Paste Sequentially pastes the next older entry each time it runs and resets when the timeout passes or a new copy arrives. Clipboard history never syncs between devices. ([clipboard history][clip], [cloud sync][sync])

### File search

v2 matches file names in Root Search and in the Search Files command, which adds a details pane and shows Recently Used when empty. The index covers the home folder, plus `/Applications` on macOS. It skips hidden files, honors `.gitignore`, `.ignore`, Git exclude files and `.rayignore`, and drops `node_modules`, `*.tmp`, caches and developer-tool state such as `.codex` and `.cargo/registry`, while keeping files you wrote yourself, such as `.claude/settings.json`. Exclude from Index writes a rule into the nearest `.rayignore`. Folders that apps keep rewriting are excluded automatically and listed so you can restore them. ([file search][file-search], [new in v2][v2])

| Setting | Default | Choices |
| --- | --- | --- |
| Search Scopes | home folder, `/Applications` | add or remove folders |
| Content Search | off | uses Spotlight or Windows Search, only when that index covers the folders |
| Include Hidden Files | off | on, off |
| Use Ignore Files | on | on, off |
| Ignore Patterns | default set | comma-separated globs |
| Index Network & Removable Drives | not documented | on, off |
| Keep Files from Removed Volumes | not documented | on, off |
| Enforce Low Disk Space Block | off | on, off |
| Include Files in Root Search | not documented | on, off |

Source: [file search][file-search].

On macOS the first launch asks to scan the home folder, or you can grant single folders, which limits results with a one-time warning. Typing a path offers Open in Finder or File Explorer. Browsing into a folder adds a Sort Folder By dropdown (⇧⌘P), which is remembered. The index stays on the device and never syncs. ([file search][file-search])

### Calculator

The calculator answers in Root Search with the expression on the left and the answer on the right. It handles units, currencies including crypto, time zones, dates, percentages, bases, colors, and live cards for weather, flights, stocks and travel time. Enter copies the answer, ⌘Enter pastes it, ⌥⌘C copies it unformatted, ⌥⇧⌘C copies question and answer. History is kept three months. Refresh Currencies is an action. The decimal separator follows the system number format. A color name alone is not previewed, so `red` does not take over the results. ([calculator][calc])

In the owner's examples, `15% tip on $8` gives the **total** $9.20. `25% off $75 split 3` gives $18.75 each. `7 min/mile to min/km` returns decimal minutes, `c4 to hz` gives about 261.626 Hz and `weeks left in this year` on November 12, 2026 gives seven. The [manual][calc] also shows minute:second pace input, speed conversions and tax included in a price.

[Inline translation](https://manual.raycast.com/translate) is separate from math but also answers in Root Search. Add `in` or `into` and a language name after the text. Raycast accepts a partial name of at least three characters, ignores two-letter codes, detects the source language and offers to copy or paste the translation. The owner's example is `今は今 in english`.

| Setting | Default |
| --- | --- |
| Syntax highlighting, Color Conversion, Flight Tracker, Weather, Stock Quotes, Travel Time (macOS) | on |
| REM/EM to pixel | 16 |
| Region: location, temperature unit, currency | current location when empty |

Sources: [calculator][calc], [settings][settings].

### Quicklinks

A quicklink is a name, a link (URL, path or deeplink), an icon, an optional Open With app (macOS) and tags. Placeholders such as `{argument name="query"}` take values when it opens, up to 3 arguments. Prefer Existing Tabs (macOS) focuses an open browser tab instead of opening a new one. Pass Selected Text as Argument fills a one-argument quicklink from the selection when it runs from a hotkey. Import takes a JSON array of `name`, `link`, `iconName`, `openWith` and skips entries whose title and content both match. Open With does not sync between macOS and Windows. ([quicklinks][ql], [cloud sync][sync])

### Emoji and symbols

Search Emoji & Symbols is a grid of 6 to 10 columns. Enter pastes into the active app, ⌘Enter copies, ⇧⌘Enter pastes and keeps the window open. Matching covers names, categories and custom keywords. AI results appear when nothing matches, or on Tab. Pinned emoji come first. To replace the system picker, bind the command to `globe` on macOS or `Win .` on Windows. ([emoji][emoji])

### System commands

The System Actions extension holds one-shot commands: Lock Screen, Sleep, Sleep Displays, Restart, Shut Down, Log Out, Screen Saver, media keys, mute and volume presets, Show Desktop, Toggle System Appearance, Open and Empty Trash, Toggle Hidden Files, Hide All Apps Except Frontmost, Quit All Apps, Restart Frontmost App and Toggle Bluetooth. macOS adds Stage Manager, Eject All Disks, Unhide All and Dismiss Notifications. Windows adds Hibernate, Energy Saver, a per-app Volume Mixer, sound devices, microphone and camera mute, HDR, Night Light, Auto Dark Mode, Wi-Fi and Airplane Mode. Quit All Apps confirms by default and has an exclusion list. ([system commands][system])

### Deeplinks

`raycast://extensions/<owner>/<extension>/<command>` launches any enabled command, with optional `launchType=background`, `arguments`, `context` and `fallbackText`. Raycast asks for confirmation every time a command is launched this way. bip differs: it opens a link that only shows a bip screen at once and asks only before a link that carries input or acts outside bip. ([deeplinks][deeplinks])

### Widgets

Widgets are cards above Root Search results while the search bar is empty, at most four in one row. ↑ selects the row, ← and → move between cards, Enter runs a card's primary action, ⌘1 to ⌘0 open numbered items. The cards always fill the row: one at full width; two as halves, a third and two thirds, or a quarter and three quarters; three as thirds, or a half and two quarters; four as quarters. ⌘+ and ⌘- resize the selected card, ⌥⌘← and ⌥⌘→ move it, ⌃X removes it, ⇧⌘, opens its settings, and Space plays or pauses a media card. Extensions can ship widgets. A widget runs while its card is visible and stops five seconds after the card hides. While Raycast is hidden it runs only on its `interval` (10 seconds minimum), saves the first complete card to disk and stops. A run must finish within 30 seconds, and an action within about 30 seconds. A widget cannot show a toast, HUD, alert or sign-in except from an action. ([widgets][widgets], [widget lifecycle][wlife])

### Menu bar commands

A `menu-bar` command puts an item in the macOS menu bar; Windows has none. The command is not a long-lived process: Raycast runs it, waits for `isLoading` to turn false, and unloads it. It runs again on its interval, when the user clicks the item (and stays loaded while the menu is open), or from Root Search. After a restart the item comes back from Raycast's database without running the command. Returning `null` removes the item. ([menu bar][menubar])

### Notifications, HUD and toasts

Raycast has three in-app feedback forms: the HUD at the bottom of the screen, which closes the main window; the toast inside the window, which turns into a HUD when the window is closed; and the confirmation alert. AI Chat can also post a system notification when a reply finishes while the chat is in the background, off by default and offered once per device. ([HUD][hud], [toast][toast], [alert][alert], [AI chat][aichat])

### Agent status, and what plays the role of an island

No desktop surface in the documents sits on the notch. Agent and AI status lives in the AI Chat: Sessions widget (working chats, chats that need attention), the AI Usage widget, an AI Usage menu bar command (since 2.11), the Dictation Pill above the current app, and background notifications. The iOS app shows a Dynamic Island activity while dictating. Raycast Agents is a separate macOS app with approval prompts in each thread and an iPhone app for remote approvals. ([widgets][widgets], [changelog 2.11][cl-211], [dictation][dictation], [agents][agents])

### Settings, storage and sync

All configuration lives in Raycast's local encrypted database and is edited in the Settings window. The only text config the manual mentions is `providers.yaml` for AI custom providers. Export Settings & Data writes a `.rayconfig` file encrypted with a passphrase of at least 8 characters. It can be imported on either OS, category by category, and merges without overwriting. Scheduled exports (Pro) run daily, weekly or monthly, and Raycast also keeps an automatic weekly backup. Cloud Sync (Pro) syncs quicklinks, snippets, notes, AI data, themes, layouts, extensions (enabled per device) and some general settings. Root Search ranking always syncs. Clipboard history, script files and credentials never do. Turning sync off and on again starts a fresh sync that can bring back deleted items. bip differs: its TOML files in `~/.config/bip` are the only source of truth and sync through your dotfiles. ([security][security], [import and export][ie], [cloud sync][sync], [changelog 2.13][cl-213])

### Windows-specific behavior

Windows needs Windows 10 or later on x64 or ARM. The Win key opens Raycast by default instead of Start, and "Show taskbar when Raycast opens" keeps the taskbar visible. Raycast handles start at login through Task Scheduler. Updates can come through the Microsoft Store. Logs go to `%LOCALAPPDATA%\Raycast\logs`. Windows adds Run as Administrator, Run as Different User and New Application Window for apps, Deep Search three folder levels into added app scopes, a Run dialog replacement ([run][run]), a Games launcher, and Open Folders in Tabs. Menu bar commands do not exist there. ([new in v2][v2], [replace Start][start], [troubleshooting][trouble], [changelog Windows 2.13][cl-win], [applications][apps], [settings][settings], [menu bar][menubar])

## Under the hood

v2 has four parts. A native host app per OS (Swift and AppKit on macOS; C#, .NET 8 and WPF on Windows) owns windows, global hotkeys and the menu bar or tray, and supervises the rest. One React and TypeScript frontend runs in the system web view (WKWebView, WebView2), with an entry point per window. One long-lived Node process holds the business logic, the database access and the extension runtime. Rust holds the data layer shared with iOS, the sync engine and the file indexer. The parts talk through platform message handlers and stdio, with typed clients generated from one interface definition. Popovers, tooltips and the action panel are native windows over the web view. ([tech blog][tech])

To show the launcher without a blank frame, v2 keeps the window ordered front at `alphaValue = 0`, turns off WebKit's occlusion detection, and waits for `_doAfterNextPresentationUpdate` before showing it. The web view is always sized for the expanded window, so leaving compact mode has nothing left to draw. On Windows, Raycast keeps Chromium from throttling the web view while unfocused. AI Chat and Notes windows are torn down when idle, so they open with a short delay when cold. ([tech blog][tech])

The file indexer is a separate Rust process. It scans the disk itself instead of reading Spotlight (v1 relied on Spotlight metadata) and stays current through filesystem events. On Windows it reads the NTFS Master File Table directly. ([tech blog][tech])

Extensions declare React components that Raycast renders natively; `react-dom` is not available. A custom reconciler serializes each render to a JSON render tree, diffs it with JSON Patch, gzips it above a size threshold and sends it over JSON-RPC on stdio. In v1 the native side drew it with AppKit; the v2 renderer is not described beyond the overall architecture. All extensions share one Node child process, each in its own worker thread (V8 isolate) with a heap limit. A worker that crashes or runs out of memory shows an error screen while Raycast keeps running. Extensions are not sandboxed for files or network and inherit Raycast's macOS permissions. v1 downloaded and verified a managed Node; v2 bundles Node. bip differs: an extension is a full NSH app drawn with real views, one engine per surface, and reaches the machine only through the kernel's checked API. ([FAQ][faq], [API blog][apiblog], [security][security], [tech blog][tech])

| Limit or timing | Value | Source |
| --- | --- | --- |
| Arguments per command, script or quicklink | 3 | [arguments][args], [quicklinks][ql] |
| Background `interval` minimum | 10 seconds on one page, 1 minute on another | [background refresh][bg], [manifest][manifest] |
| Background scheduling | inexact; the OS picks the moment to save energy; a run is killed after a timeout scaled to the interval | [background refresh][bg] |
| Background refresh for Store installs | off until the user opens the command or enables it | [background refresh][bg] |
| `Cache` default capacity | 10 MB, LRU, files on disk in the support directory | [cache][cache] |
| `LocalStorage` | per extension, shared by its commands, in the encrypted database, not for large data | [storage][storage] |
| Widget grace period, run timeout | 5 s, 30 s | [widget lifecycle][wlife] |
| Dictation session | 20 minutes | [dictation][dictation] |
| Memory after some use | about 350 to 450 MB in v2, against 200 to 300 MB in v1; Node backend 150 to 200 MB of that | [tech blog][tech] |

`ray develop` shows the extension at the top of Root Search, reloads commands on save (a setting can turn this off), streams logs to the terminal, and keeps the last good build running when a build fails. The CLI talks to Raycast through URL schemes and a pid file, not a server. Store extensions update in the background. Raycast itself updates automatically; on macOS it ships signed and notarized outside the App Store and needs macOS Tahoe on Apple silicon. macOS logs are in `~/Library/Logs/com.raycast.macos`. ([CLI][cli], [API blog][apiblog], [extensions][ext], [security][security], [new in v2][v2], [troubleshooting][trouble])

## Left out of bip

| Raycast feature | Why it is not in bip |
| --- | --- |
| AI Chat, Quick AI, AI Commands, presets, memory, MCP server | DESIGN.md lists AI chat and MCP as not planned |
| Dictation and the Dictation Pill | not planned in DESIGN.md |
| Raycast Notes | an extension if wanted, per DESIGN.md |
| Snippet expansion | after M4, needs Accessibility |
| Window management and layouts | after M4, needs Accessibility |
| Search Menu Bar Items, Switch Windows | after M4, need Accessibility |
| Cloud Sync and Teams | bip syncs through dotfiles and has no accounts |
| Store and Raycast extensions | Raycast extensions do not run in bip |
| Focus, Auto Quit, Translate, Screenshots, Calendar, Contacts | not in the DESIGN.md feature table |
| Themes and Theme Studio | bip has its own visual design; `theme.toml` overrides its tokens |
| Raycast Agents, iOS app | separate products |

## Not verified

The manual disagrees with itself on the default launcher hotkey. The Settings page gives ⌥Space on macOS and the Win key on Windows, the Keyboard Shortcuts page says ⌘Space and Alt Space, and the Search Bar page says ⌘Space and Ctrl Space. This file uses the Settings page. ([settings][settings], [shortcuts][shortcuts], [search bar][search-bar])

The Windows Pop to Root key is ⇧Esc on the Keyboard Shortcuts page, but the Troubleshooting page says the default Pop to Root binding is disabled on Windows because Ctrl Esc opens Start. ([shortcuts][shortcuts], [troubleshooting][trouble])

Root Search shortcuts conflict between pages. Add to Favorites is ⌘F on two lists and ⇧⌘F on a third. Configure Command is ⇧⌘, on the Action Panel and Aliases pages, but ⌘, on the Keyboard Shortcuts page, where ⇧⌘, is Configure Extension. Disable Command is ⇧⌘D or ⌃⇧⌘D. Move Favorite is ⌘↑/⌘↓ or ⇧⌘↑/⇧⌘↓. ([action panel][action-panel], [shortcuts][shortcuts])

The minimum background interval is 10 seconds on the Background Refresh page and 1 minute on the Manifest page. ([background refresh][bg], [manifest][manifest])

Undocumented: the size of the main window, where it sits on the chosen screen, the default "Show Raycast on" screen, the default Pop to Root delay and the default clipboard retention. A 2.12 fix for the window "opening off-center after display changes" suggests it is centered, but no page says so. ([changelog 2.12][cl-212])

The Security page and the extensions blog post describe v1 (a downloaded Node, AppKit rendering). The tech blog says v2 bundles Node and keeps the extension stack, but it does not say whether one worker per extension and the JSON-RPC render tree are unchanged in v2. ([security][security], [API blog][apiblog], [tech blog][tech])

The location of Raycast's database on disk and its encryption scheme are not documented. No third-party sources were used.

[quickstart]: https://manual.raycast.com/quickstart
[search-bar]: https://manual.raycast.com/search-bar
[action-panel]: https://manual.raycast.com/action-panel
[aliases]: https://manual.raycast.com/command-aliases-and-hotkeys
[shortcuts]: https://manual.raycast.com/keyboard-shortcuts
[hyper]: https://manual.raycast.com/hyper-key
[settings]: https://manual.raycast.com/settings
[v2]: https://manual.raycast.com/new-in-v2
[clip]: https://manual.raycast.com/clipboard-history
[file-search]: https://manual.raycast.com/file-search
[calc]: https://manual.raycast.com/calculator
[ql]: https://manual.raycast.com/quicklinks
[emoji]: https://manual.raycast.com/emoji-symbols
[system]: https://manual.raycast.com/system-commands
[scripts]: https://manual.raycast.com/script-commands
[apps]: https://manual.raycast.com/applications
[widgets]: https://manual.raycast.com/widgets
[sync]: https://manual.raycast.com/cloud-sync
[ie]: https://manual.raycast.com/import-export
[ext]: https://manual.raycast.com/extensions
[trouble]: https://manual.raycast.com/troubleshooting
[games]: https://manual.raycast.com/games
[run]: https://manual.raycast.com/run
[start]: https://manual.raycast.com/replace-start-menu
[aichat]: https://manual.raycast.com/ai/ai-chat
[dictation]: https://manual.raycast.com/ai/dictation
[agents]: https://manual.raycast.com/agents/quickstart
[terms]: https://developers.raycast.com/information/terminology
[lifecycle]: https://developers.raycast.com/information/lifecycle
[bg]: https://developers.raycast.com/information/lifecycle/background-refresh
[deeplinks]: https://developers.raycast.com/information/lifecycle/deeplinks
[args]: https://developers.raycast.com/information/lifecycle/arguments
[manifest]: https://developers.raycast.com/information/manifest
[security]: https://developers.raycast.com/information/security
[cli]: https://developers.raycast.com/information/developer-tools/cli
[faq]: https://developers.raycast.com/misc/faq
[ui]: https://developers.raycast.com/api-reference/user-interface
[list]: https://developers.raycast.com/api-reference/user-interface/list
[ap-api]: https://developers.raycast.com/api-reference/user-interface/action-panel
[nav]: https://developers.raycast.com/api-reference/user-interface/navigation
[wsb]: https://developers.raycast.com/api-reference/window-and-search-bar
[hud]: https://developers.raycast.com/api-reference/feedback/hud
[toast]: https://developers.raycast.com/api-reference/feedback/toast
[alert]: https://developers.raycast.com/api-reference/feedback/alert
[menubar]: https://developers.raycast.com/api-reference/menu-bar-commands
[storage]: https://developers.raycast.com/api-reference/storage
[cache]: https://developers.raycast.com/api-reference/cache
[clip-api]: https://developers.raycast.com/api-reference/clipboard
[clipboard]: https://manual.raycast.com/clipboard-history
[wlife]: https://developers.raycast.com/widgets/lifecycle
[tech]: https://raycast.com/blog/a-technical-deep-dive-into-the-new-raycast
[apiblog]: https://www.raycast.com/blog/how-raycast-api-extensions-work
[cl-mac]: https://www.raycast.com/changelog/macos
[cl-win]: https://www.raycast.com/changelog/windows
[cl-29]: https://www.raycast.com/changelog/macos/2-9
[cl-211]: https://www.raycast.com/changelog/macos/2-11
[cl-212]: https://www.raycast.com/changelog/macos/2-12
[cl-213]: https://www.raycast.com/changelog/macos/2-13
[cl-214]: https://www.raycast.com/changelog/macos/2-14
[cl-215]: https://www.raycast.com/changelog/macos/2-15
[cl-217]: https://www.raycast.com/changelog/macos/2-17
[cl-218]: https://www.raycast.com/changelog/macos/2-18
[sc-repo]: https://github.com/raycast/script-commands
[sc-args]: https://github.com/raycast/script-commands/blob/master/documentation/ARGUMENTS.md
[sc-modes]: https://github.com/raycast/script-commands/blob/master/documentation/OUTPUTMODES.md
