# Vorssaint

Vorssaint is a macOS menu bar utility that bundles keep awake, cleaning mode, a per-app volume mixer, an app and window switcher, a Dynamic Island and many smaller tools behind one status item. This file was written from the source of `vorssaint/vorssaint-utils` at revision `b30e70c` (2026-12-18); the installed app is 3.4.7. The project is GPL-3.0-or-later, so this file only describes behavior, defaults and facts in new words, and nobody building bip should need the source open.

Paths in backticks are relative to the repository root. Preference names are the app's `UserDefaults` keys in the domain `com.vorssaint.utils`.

## Where things are

| Surface | What opens it | Display and position | Size | Top to bottom | What closes it, where focus goes |
| --- | --- | --- | --- | --- | --- |
| Menu bar panel | Left click on the status item. With the island's "app panel" option on, the same click opens the panel inside the island instead | An `NSPopover` hanging from the status item, preferred edge below it, on the display whose menu bar holds the icon | 332 pt wide (12 pt padding, 308 pt content). Height follows the content, at least 220 pt, capped at the usable screen height minus 28 pt, and never under 360 pt for that cap | Update banner when one is pending, brand mark (28 pt), a row of icon-only section tabs (30 pt high), one section at a time in a scroll view, footer with Settings and Quit buttons (30 pt) | Escape while the panel has focus, a click on the status item, a click outside, or any action that hands work elsewhere. Escape typed in Settings or in a popover opened from the panel stays there. Behavior is application-defined, so the panel stays open while you use Settings. `Sources/Vorssaint/UI/MenuPanel/MenuPanelView.swift`, `Sources/Vorssaint/App/AppDelegate.swift`, `Sources/Vorssaint/App/StatusItemAnchorSupport.swift` |
| Status item context menu | Right click on the status item (unless right click is set to toggle keep awake) | Native menu under the icon | Native | Enable or Disable keep awake, an "Activate for" submenu (15m, 30m, 1h, 2h, 4h, 8h, indefinitely) shown only while inactive, Cleaning mode, separator, Settings (⌘,), About, Uninstall and Shelf when those features are installed, Check for updates, Quit (⌘Q) | Native menu dismissal. An open panel closes first so the menu can appear. `Sources/Vorssaint/App/AppDelegate.swift` |
| Cleaning overlay, default | Cleaning mode from the panel's utilities, the context menu or the command bar | One borderless panel per display, each covering that display's whole frame, at the shielding window level, on all Spaces and over full-screen apps | Full display. Content block at most 460 pt wide, centered | Keyboard symbol, title, subtitle, five progress dots (12 pt), Unlock button (at least 130 pt wide), a hint that the mouse still works | Five Escapes or a click on Unlock. The panels never become key and never activate the app, so focus stays with the app that had it. `Sources/Vorssaint/Services/CleaningMode/CleaningModeManager.swift`, `Sources/Vorssaint/UI/CleaningMode/CleaningOverlayView.swift` |
| Cleaning overlay, screen visible | Same, with "keep screen visible" on | Same full-display panels, transparent, with a small card in the top right corner, 40 pt from the top and 24 pt from the right | Card sized to content | Keyboard icon (28 pt), title, subtitle with five small dots (6 pt), small Unlock button | Same as above |
| App switcher | Holding the switcher shortcut (⌘Tab by default) past the appearance delay | Centered on the visible frame of the chosen display: the one under the pointer by default, or the menu bar display, or the display of the window that was in front. Window level `statusBar`, on all Spaces including full-screen ones | A grid of cards, each 288 × 214 pt at the default "normal" size (scale 0.75, 1.0, 1.4 or 1.8). The grid may use 92% of the visible width and 85% of the visible height, then scrolls | Optional search field when typing, a grid of window cards (thumbnail above a two-line title), an optional shortcut hint bar under the large-icon layout | Releasing the modifier or Return commits and activates the chosen window; Escape cancels and leaves focus where it was; a click outside dismisses. `Sources/Vorssaint/Services/Switcher/AppSwitcher.swift`, `Sources/Vorssaint/Services/Switcher/SwitcherSupport.swift` |
| Dynamic Island, closed | Turning the island on. It is off by default | At the camera housing of the chosen display; on a display without a notch, a capsule inside the menu bar at top center by default, or a drawn notch hanging from the top edge | Camera width plus wings. A wing grows at most 220 pt for an activity, 260 for music, 280 for a download, 300 for an event, 340 for a notice, 380 for a mirrored notification. Hover adds up to 10 pt per side and 5 pt of height; a capsule only widens | Left of the camera and right of the camera, one activity each, or nothing | Never closes; it hides in Mission Control and, optionally, in full screen. `Sources/Vorssaint/Services/Notch/NotchSupport.swift`, `Sources/Vorssaint/Services/Notch/NotchWindowHost.swift` |
| Dynamic Island, open | Click on the closed island, the island shortcut, or hover when "open on hover" is on | Grows down from the same spot | Spacious (default) 560 × 370 pt; Compact 480 × 286 pt; Custom 360 to 600 pt wide and 260 to 640 pt high, default 440 × 480 | Top row of the page's own controls on either side of the camera (36 pt), the page, a bottom inset (16 pt). Sections are reached through a sections button or ⌘K | Escape steps back and then closes, a click elsewhere, another app becoming active. An island opened by hover also closes when the pointer leaves, after the close delay. `Sources/Vorssaint/Services/Notch/NotchService.swift` |
| Clipboard history window | ⌃⌥⌘V, or a click on the optional clipboard preview item in the menu bar. With the island on, it opens inside the island by default | List layout: a floating window that reopens at its saved origin, centered on the pointer's display the first time. Cards layout: a shelf that rises from below the bottom edge of the screen | List 560 × 420 pt by default, at least 560 × 300, plus 280 × 80 with the preview sidebar, never larger than the visible frame minus 32 pt. Cards shelf 335 pt high | Search field, entries, optional preview sidebar | Picking an entry closes it and pastes into the app that was in front. `Sources/Vorssaint/Services/Clipboard/ClipboardHistorySupport.swift`, `Sources/Vorssaint/Services/Clipboard/ClipboardHistoryService.swift` |
| Settings window | Settings in the panel footer, the context menu, or ⌘, inside the island | Opens on the current Space, also over a full-screen app | At least 772 × 528 pt, preferred height 838 pt | Sidebar of pages and the selected page | Normal window close. `Sources/Vorssaint/UI/Settings/SettingsSearchSupport.swift` |

The panel shows one section at a time. The sections, in default order, are Keep awake, Brightness, Mixer, System, Network, Disk, Power, Fan control, Utilities, Controls, Toggles and Wallpaper; each can be hidden or reordered, and a section whose feature is not installed does not appear. When the active section is hidden, the panel falls back to the first visible one. `Sources/Vorssaint/UI/MenuPanel/PanelLayout.swift`

The Keep awake section reads, top to bottom: a status line and an on/off switch on one row, with +15m, +30m and +1h chips beside it while a timed session runs; a row of duration chips (15m, 30m, 1h, 2h, 4h, 8h, ∞) and an "Until" chip, folding into two rows of four when the panel is too narrow; a hint line that turns into a battery warning when the battery limit would stop any session at once; an Options disclosure (active icon and tint, allow display sleep, start at launch, Automation with its own disclosure and condition badges, move pointer with its interval); a divider; the closed-lid switch with its caption. `Sources/Vorssaint/UI/MenuPanel/MenuPanelView.swift`

The Mixer section reads, top to bottom: an output picker for all apps, a picker for the system alert sound output, a microphone picker, a divider, one row per app (icon, name, a dot while playing, a slider, the percentage, an actions menu), a divider, and an Options disclosure (hide idle apps, lower volume when headphones disconnect, precise volume keys, output switcher, the list of hidden apps). `Sources/Vorssaint/UI/MenuPanel/MixerSection.swift`

## Keys

| Key | Scope | Default state | Does |
| --- | --- | --- | --- |
| ⌃⌥⌘K | global | on | Toggle keep awake (starts the last pick) |
| ⌃⌥⌘V | global | on | Clipboard history |
| ⌘Tab, ⇧⌘Tab | global, while the switcher runs | switcher on, feature not installed on first run | App and window switcher, forward and back |
| ⌘\` | global, while the switcher runs | on | Cycle windows of the frontmost app |
| ⌥Tab | global | off | Switcher over all windows |
| ⌃⌥⌘I | global | off | Open the island |
| ⌥Space | global | off | Command bar |
| ⌃⌘V | global | on | Quick panel of favorite tools |
| ⌃⌥⌘D | global | on | File shelf |
| ⌃⌥⌘S | global | off (feature off) | Next audio output |
| Escape | panel | | Close the panel; an input method that is composing keeps the first Escape |
| Space, Return | panel | | Delivered to the focused control unless a text field is editing |
| Escape ×5 | cleaning mode | | Unlock; each press within 6 s of the previous one; any other key, modifier or media key resets the count; key repeat never counts |
| Tab or the session key, ⇧ with it | switcher | | Next or previous card; a fresh press wraps, a held key stops at the end |
| ← → ↑ ↓ | switcher | | Move by one card, or by one row |
| Return | switcher | | Commit |
| Escape | switcher | | Cancel |
| W, Q | switcher, as the first letter typed | | Close the highlighted window, quit its app; one item per press, repeat ignored |
| S | switcher | off | Pin the search open so the modifier can be released |
| other letters, Delete | switcher | | Type into, or delete from, the search |
| scroll wheel, middle click | switcher | | Move the selection; close the window under the pointer |
| ⌘K | open island | | Show or hide the sections chooser |
| ⌥⌘ + letter | open island | | Jump to a section: C controls, V mixer, M music, B clipboard, S captures, F files, I system, T tools, A calendar, N notifications, R timer, W camera, D downloads, P scratchpad, G agents, O watch |
| ⌃Tab, ⌃⇧Tab | open island | | Next or previous section |
| ⌘, | open island | | The island's page in Settings |
| Escape | open island | | Step back, then close |

Sources: `Sources/Vorssaint/Core/GlobalShortcut.swift`, `Sources/Vorssaint/Core/Defaults.swift`, `Sources/Vorssaint/Services/Switcher/AppSwitcher.swift`, `Sources/Vorssaint/Services/Switcher/SwitcherSupport.swift`, `Sources/Vorssaint/Services/Notch/NotchSupport.swift`, `Sources/Vorssaint/Services/Notch/NotchService.swift`, `Sources/Vorssaint/App/AppDelegate.swift`. Global shortcuts are Carbon hotkeys; a shortcut that macOS already owns can be "taken over", which switches the system's symbolic hotkey off while the feature runs. `Sources/Vorssaint/Services/SystemShortcutTakeover.swift`

## Features

### Menu bar status item

The status item shows the app's glyph. While keep awake runs, the glyph changes to the chosen active icon (five choices) in the chosen tint (orange by default, or green, blue, purple, pink, none). An optional countdown sits beside it: `h:mm` with an hour or more left, `N min` under an hour (never below 1), and `∞` for a session without an end. The title refreshes every 30 s with 5 s tolerance, and only while a session runs and the countdown is on. Pinned system readings can follow the countdown in the same item or get items of their own. `Sources/Vorssaint/App/StatusItemController.swift`

Opening the app again from Finder or Spotlight while it runs forces the icon back and opens the panel, so a hidden icon cannot strand the app. `Sources/Vorssaint/App/AppDelegate.swift`

### Keep awake

A session holds the IOKit assertion against idle system sleep. Unless the display may sleep, it also holds the assertion against idle display sleep. If either assertion cannot be created the session ends at once. `Sources/Vorssaint/Services/KeepAwakeManager.swift`

Starting from any chip, the hotkey, the context menu or the switch records that pick: a duration becomes the new default duration, and an end time sets the switch to restart that end time. The switch and the hotkey restart the last pick: its end time if that has not passed, else its duration. An end time picked in the Until popover that has already passed today means tomorrow; a saved end time that has passed is never rolled to tomorrow by the switch. Clicking the highlighted chip stops the session. Extending adds the minutes to whichever is later, the current end or now. `Sources/Vorssaint/Services/KeepAwakeManager.swift`, `Sources/Vorssaint/Services/KeepAwakeAutomationSupport.swift`

| Setting | Default | Choices |
| --- | --- | --- |
| Default duration | indefinite (0) | 0, 15, 30, 60, 120, 240, 480 minutes |
| Battery limit | 10% | off, 5, 10, 15, 20% |
| Allow display sleep | off | on, off |
| Start at launch | off | on, off |
| Right click toggles keep awake | off | on, off |
| Show countdown in menu bar | off | on, off |
| Move pointer | off | on, off; interval 1, 2, 5 (default), 10, 15 minutes |
| Automation: external display connected | off | on, off |
| Automation: connected to power | off | on, off; delay after unplugging 0 to 60 s in steps of 5, default 0 |
| Automation: chosen apps running | off | on, off; a list of bundle ids |
| Automation match | Any | Any, All |
| Pause while locked | off | on, off |
| Closed lid | off | on, off |
| Dim built-in display while lid closed | off | on, off |
| Hotkey | ⌃⌥⌘K, enabled | any shortcut |

Sources: `Sources/Vorssaint/Core/Defaults.swift`.

The battery limit applies only on battery power, at or below the limit. It is checked when a session starts and every 30 s after (5 s tolerance). A session ended by the battery or by its timer posts a notification; a manual stop does not. The panel shows the battery warning so a chip that seems to do nothing explains itself. `Sources/Vorssaint/Services/KeepAwakeManager.swift`

Automation evaluates when displays change (after 0.35 s), when the power source changes (after 0.1 s), and when the running-apps list changes (after 0.1 s). It watches the running-apps list rather than launch notifications because some helper apps nested in another bundle never post them. An external display means any online display that is not built in. In Any mode one matching condition starts a session; in All mode every enabled condition must match, and losing one ends it. The app condition counts as enabled only when the list has an app. `Sources/Vorssaint/Services/KeepAwakeManager.swift`, `Sources/Vorssaint/Services/KeepAwakeAutomationSupport.swift`

These rules surprise people rebuilding it. Automation never starts a session the battery limit would end at once. Stopping an automatic session by hand suppresses automation until its conditions stop holding; changing an automation setting lifts the suppression. A timed manual session whose time runs out while the conditions hold turns into an automatic session instead of ending. An open-ended manual session that has seen external power follows the power rule too, so unplugging ends it after the delay; a session you began while on battery is not touched, and a timed session keeps its end. Only the power condition gets a grace period. `Sources/Vorssaint/Services/KeepAwakeManager.swift`, `Sources/Vorssaint/Services/KeepAwakeAutomationSupport.swift`

Pause while locked listens for the screen lock and unlock notifications and reads the session dictionary's lock flag at start. On lock it releases the assertions, restores lid sleep, and stops the battery watch and the pointer timer; on unlock it resumes, or ends the session if its end passed while locked. `Sources/Vorssaint/Services/KeepAwakeManager.swift`

Moving the pointer needs Accessibility. On each tick it posts a mouse-moved event 1 pt to the right (or left, down, up when at an edge, staying 2 pt inside the display), then 80 ms later moves it back, but only if the pointer is still within 2 pt of where it was put. The timer tolerance is 10% of the interval, at most 10 s. `Sources/Vorssaint/Services/KeepAwakeManager.swift`

A manual session is saved as its end time (0 for none) and its preset. Quitting keeps the record; every other end clears it. At the next launch a saved session resumes with the time it has left, or stays ended if its end passed; a restored session takes the place of start-at-launch. Automatic and launch sessions are not saved. `Sources/Vorssaint/Services/KeepAwakeManager.swift`

Closed lid uses `pmset disablesleep 1`. The first time, one administrator prompt installs `/etc/sudoers.d/vorssaint-clamshell`, mode 0440, granting the user's numeric uid (not the user name, which can be an email address on managed Macs) passwordless `sudo` for exactly `/usr/bin/pmset disablesleep 1` and `/usr/bin/pmset disablesleep 0`. The install removes two older rule names, writes the file, checks it with `visudo -c -f`, and deletes it if the check fails. Whether the rule works is tested by running the real call with `sudo -n` and the current state, because `sudo -l` reported a working rule where the call still asked for a password. `Sources/Vorssaint/Services/ShellSupport.swift`, `Sources/Vorssaint/Services/SudoersSupport.swift`

Closed lid follows the session: it is switched on when a session starts with the preference on and off when the session ends or pauses. Before switching sleep off, the app writes the marker `vorssDisabledSleep`; it clears the marker only after sleep is confirmed back on. If the passwordless call fails, setup is retried once; if setup fails again or the install prompt is declined, the closed-lid preference turns itself off and shows an error. If turning sleep back on through the rule fails, it falls back to an administrator prompt. `Sources/Vorssaint/Services/KeepAwakeManager.swift`

After sleep is restored, macOS does not re-check a lid that closed during the session, so the app asks the system to sleep if the lid is shut. It does so only when the system's lid policy allows sleep, no external display is connected while on power, and no live assertion applies to lid close. A refused request is retried every 0.5 s, up to 10 times, because `pmset` returns before the kernel takes the change. Quit does this synchronously. `Sources/Vorssaint/Services/KeepAwakeManager.swift`, `Sources/Vorssaint/Services/KeepAwakeAutomationSupport.swift`

Dimming saves the built-in display's brightness under `vorssDimmedDisplaySavedBrightness`, sets it to zero when the lid closes, and restores it on open with up to 6 tries 0.5 s apart; a crash leaves the saved value for the next launch to restore. Lid state comes from an `IOPMrootDomain` interest notification, not polling. `Sources/Vorssaint/Services/KeepAwakeManager.swift`

bip differs: after a crash DESIGN.md keeps closed-lid mode off until you turn it on again, while Vorssaint's recovery turns it back on when a restored session still has the preference set.

### Cleaning mode

Starting checks Accessibility first; without it an alert offers to open System Settings and nothing locks. It then installs an event tap at the HID level, at the head, that drops key down and up, modifier changes, scrolling, gestures and system-defined events (media, brightness, volume, power key). Mouse buttons and pointer movement pass through so Unlock can be clicked. It also suspends key debounce, click debounce, middle click, mouse navigation, mouse button shortcuts and the radial menu, and resumes them afterwards from their current settings. `Sources/Vorssaint/Services/CleaningMode/CleaningModeManager.swift`

| Setting | Default | Choices |
| --- | --- | --- |
| Keep screen visible | off | on, off |
| Shortcut | none | none |

The unlock counts five deliberate Escape presses. A press counts if it lands within 6 s of the last one; a longer gap restarts the count at 1. Every other key, every modifier change and every media key resets it, and repeats never count. The source explains 6 s: at 2 s a slow, careful person could never finish. `Sources/Vorssaint/Services/CleaningMode/CleaningUnlockCounter.swift`, `Sources/Vorssaint/Services/CleaningMode/CleaningModeManager.swift`

If macOS disables the tap, the app resets the count and re-enables it, but only while the login session is active and Accessibility is still granted; otherwise it unlocks. Switching to another user ends the lock, and the suspended features resume only when the session returns. A separate relay keeps dropping events and counting Escapes while the main thread is stalled. An unlock waits for the real release of any mouse button pressed during the lock, so no click is cut in half, but waits at most 5 s. Overlays are rebuilt when displays change, reusing panels whose frame did not change. There is no timeout. `Sources/Vorssaint/Services/CleaningMode/CleaningModeManager.swift`, `Sources/Vorssaint/Services/CleaningMode/CleaningMouseReleaseGate.swift`

bip differs: DESIGN.md refuses to lock while Secure Input is on; Vorssaint has no such check.

### Volume mixer

The mixer needs macOS 14.4 and the System Audio Recording permission. It lists every app holding an audio connection, with a dot for those playing now. Audio from a helper process counts toward the regular app responsible for it, or to the nearest regular app up its parent chain, at most 6 levels; unowned audio goes into one shared "other audio" row. An app without a bundle id gets a row keyed by its name. `Sources/Vorssaint/Services/Audio/MixerRoutingSupport.swift`

An app is tapped only when its volume is not 100%, or it has a chosen output, or "move all audio" needs it. Merely listing an app never taps it. A tap mutes the app's own output and replays it through a private aggregate device at the slider's gain. The slider runs 0 to 200%; the gain is the position squared, so 50% is −12 dB and 200% is 4× (+12 dB), clamped at 4×. Saved volumes from older versions are converted so loudness does not change. `Sources/Vorssaint/Services/Audio/MixerRoutingSupport.swift`, `Sources/Vorssaint/Services/Audio/AppVolumeMixer.swift`

A tap that is already playing stays up when the slider returns to 100%, because the replayed sound is about 28 ms late and switching back cuts the sound for a moment. It is released by an explicit reset or once the app goes quiet. `Sources/Vorssaint/Services/Audio/MixerRoutingSupport.swift`

Every tap passes through a peak limiter with a ceiling of 0.944, a 256-frame lookahead, instant attack and a 160 ms release. Blocks that stay under the ceiling pass through untouched and the limiter idles. `Sources/Vorssaint/Services/Audio/BoostLimiter.swift`

The stereo mixdown tap divides an app's level by the number of channel pairs of a multichannel output (Apple bug FB13479345). The mixer corrects for it, at most 4×, using the narrowest output the app plays to; after an output change it plays uncorrected until the new width is read. Rising corrections ramp over 30 ms, falling ones over 5 ms. `Sources/Vorssaint/Services/Audio/MixerRoutingSupport.swift`

| Setting | Default | Choices |
| --- | --- | --- |
| Per-app volume | 100% | 0 to 200% |
| Per-app output | follows the default | any output, or AirPlay |
| Show Finder | on | on, off |
| Hide idle apps | off | on, off |
| Hidden apps | none | per app |
| Allow volume for Discord and Teams | off | per app |
| Lower volume when headphones disconnect | off | on, off; level 25% by default, 0 also mutes |

Sources: `Sources/Vorssaint/Core/Defaults.swift`.

Some apps are never tapped. Pro audio hosts, such as Logic and Ableton Live, are matched by bundle prefix. Zoom is always left alone. Discord (all channels) and Teams are left alone unless you allow them, because replaying a call app's audio under Vorssaint's process defeats the call app's exclusion of its own audio from screen sharing. `Sources/Vorssaint/Services/Audio/MixerRoutingSupport.swift`

A failed tap build is counted per app and configuration (audio objects plus output). Two failures with the same configuration stop retries; a changed configuration starts the count again. A format change during renegotiation unmutes the original and retries once after 0.5 s. A tap made without permission shows a permission hint in place of the rows; the hint never shows while some tap is working. `Sources/Vorssaint/Services/Audio/AppVolumeMixer.swift`, `Sources/Vorssaint/Services/Audio/MixerRoutingSupport.swift`

When a chosen output disappears, the app plays on the default output, its row says the device is missing, and the choice is kept for when it returns. Picking an output for all apps switches the system default and, when that succeeds, clears the per-app choices. A sample-rate change rebuilds the affected tap. HAL changes are folded together within 0.2 s, and a tap whose app lost its audio objects is kept briefly before being dropped. `Sources/Vorssaint/Services/Audio/MixerRoutingSupport.swift`, `Sources/Vorssaint/Services/Audio/AppVolumeMixer.swift`

### App switcher

The switcher lists windows, not apps, ordered by recent use. A window you focused is ranked by that history alone, so the next card is always the window used before the current one, whichever app owns it. Windows never focused follow, by their app's recency and then by front-to-back order. The history keeps 256 windows. `Sources/Vorssaint/Services/Switcher/WindowUseOrder.swift`

The tap runs at the session level and needs Accessibility. Without Accessibility it passes every event through and drops an open session. A release of the modifier before the 100 ms appearance delay commits to the previous window without showing anything. `Sources/Vorssaint/Services/Switcher/AppSwitcher.swift`, `Sources/Vorssaint/Services/Switcher/SwitcherSupport.swift`

| Setting | Default | Choices |
| --- | --- | --- |
| Enabled | on (feature not installed on first run) | on, off |
| Take over the macOS ⌘Tab and ⌘\` | off | on, off |
| Apps without windows | Finder only | none, Finder only, all apps (forced to all when taking over) |
| Minimized windows | in order | in order, at the end, hidden |
| Treat hidden apps like minimized | on | on, off |
| Show full-screen windows | on | on, off |
| Current Space only | off | on, off |
| Current display only | off | on, off |
| Display | under the pointer | under the pointer, menu bar display, display of the front window |
| Appearance delay | 100 ms | 0 to 500 ms |
| Columns | auto | auto, 2 to 10 |
| Preview size | normal | small, normal, large, extra large |
| Simple mode, no captures | off | on, off |
| Large icons, one per app | off | on, off |
| One entry per app | off | on, off |
| Pointer hover changes selection | on | on, off |
| Per-app rule | none | show without windows, windows only, hidden |
| Apps that pause thumbnails | none | list |

Sources: `Sources/Vorssaint/Core/Defaults.swift`, `Sources/Vorssaint/Services/Switcher/SwitcherSupport.swift`, `Sources/Vorssaint/Services/Switcher/SwitcherModels.swift`.

Taking over switches off the WindowServer symbolic hotkeys 1 (⌘Tab), 2 (⇧⌘Tab), 27 (next window) and 220 (previous window), but only those whose live binding matches the switcher's own keys, only while the tap is installed, and never while Secure Input hides keys from the tap or while a game covers the screen with its own full screen. The ids switched off are written to a marker first, given back on quit, and given back at the next launch after a crash. A wake re-checks the table 3 s later. `Sources/Vorssaint/Services/Switcher/AppSwitcher.swift`, `Sources/Vorssaint/Services/SystemShortcutTakeover.swift`

While Secure Input is on, the switcher registers Carbon hotkeys for its shortcuts as stand-ins, since modifier changes still reach the tap but keys do not. If those cannot register, macOS gets its switcher keys back. An open session is dropped either way. `Sources/Vorssaint/Services/Switcher/AppSwitcher.swift`

Thumbnails come first from the private `CGSHWCaptureWindowList`, asked for best resolution and to ignore the clip shape, so minimized windows, windows on other Spaces and windows parked by Stage Manager return real content. A capture that returns only part of a window (one hanging off a display) falls back to ScreenCaptureKit. Thumbnails are at most 640 px on the long edge, cached up to 48 windows within 64 MiB. Without Screen Recording the switcher shows app icons and titles. `Sources/Vorssaint/Services/Switcher/WindowPreviewProvider.swift`, `docs/PERMISSIONS.md`

### Dynamic Island

The island is off by default. It is a borderless, non-activating panel on all Spaces, joined to a private Space of its own so swiping between desktops does not slide it. A resting island sits at the status-bar level so status items beside it stay clickable; an open one, a notice or a hover sits one level above. The window is framed to the island's current size, and it ignores mouse events while hidden or concealed for Mission Control. `Sources/Vorssaint/Services/Notch/NotchWindowHost.swift`, `Sources/Vorssaint/Services/Notch/NotchOverlaySpace.swift`

Display choice: Automatic takes the first built-in display with a notch, then any notched display, then the main display, so with the lid closed it lands on the main display. Built-in hides the island while the lid is closed. Main always uses the main display. Follow pointer moves it to the display the pointer was last on. All displays does that and also shows a closed island on every other display. On a display without a notch the island is a capsule in the menu bar by default; a capsule fit moves it ±40 pt wider, ±4 pt taller and up to 20 pt down. On a notched display a camera fit of ±10 pt by ±6 pt hides a stray edge of the real notch. `Sources/Vorssaint/Services/Notch/NotchSupport.swift`

States: hidden, closed (resting at the camera, possibly empty), closed with one activity on each side, a notice (a short banner that widens the closed island), peeking, and open. What the closed island shows while nothing happens defaults to music while it plays; the other choices are nothing, battery and agents. `Sources/Vorssaint/Services/Notch/NotchSupport.swift`, `Sources/Vorssaint/Core/Defaults.swift`

Long-running activities compete for the closed island in this order: timer, watch, downloads, agents, calendar, music, keep awake. Keep awake is last because it can run all day; it is off by default and shows minutes left rounded up, such as `30m` or `1h35`. A timer or event can pair with a second activity on the other side. When several compete, the island can show a chooser on hover instead of opening. `Sources/Vorssaint/Services/Notch/NotchSupport.swift`, `Sources/Vorssaint/Services/Notch/NotchKeepAwakeSupport.swift`

Short notices have a priority and a duration. A new notice replaces the current one if its priority is equal or higher; while the pointer holds a notice open, only the same kind or a higher priority replaces it.

| Notice | Priority | Shown for |
| --- | --- | --- |
| Volume, brightness, keyboard light, microphone, input source | 3 | 1.6 s |
| Screenshot preview | 2 | 12 s |
| Timer, watch | 2 | 6 s |
| Agents | 1 | 5 s |
| Battery, accessory | 1 | 4 s |
| Mirrored system notification | 1 | 3 s |
| Download | 0 | 6 s |
| Track change | 0 | 3 s |
| Copied to clipboard | 0 | 2.5 s |

Sources: `Sources/Vorssaint/Services/Notch/NotchSupport.swift`.

Hover and click timing. With "open on hover" off (the default), hovering only swells the closed island and a click opens it. With it on, the island opens after the hover delay (0.25 s by default, 0.10 to 1.0 s) without taking keyboard focus, or peeks if "expand fully on hover" is off. Separate short passes never add up toward the delay, and leaving early cancels it. An island opened by hover closes after the close delay (0.18 s by default, 0.10 to 2.0 s) when the pointer leaves; one opened by click closes on a click elsewhere, Escape, or another app becoming active. Pinning keeps it open. `Sources/Vorssaint/Services/Notch/NotchService.swift`, `Sources/Vorssaint/Services/Notch/NotchSupport.swift`, `Tests/NotchHoverTests.swift`

| Setting | Default | Choices |
| --- | --- | --- |
| Enabled | off | on, off |
| Display | Automatic | Automatic, Built-in, Main, Follow pointer, All displays |
| Shape without a notch | capsule | capsule, notch |
| Size | Spacious | Compact, Spacious, Custom |
| Open on hover | off | on, off |
| Expand fully on hover | on | on, off |
| Hover delay, close delay | 0.25 s, 0.18 s | 0.10 to 1.0 s, 0.10 to 2.0 s |
| Haptic feedback: light trackpad taps when it opens, changes section or adjusts timer minutes | on | on, off |
| Close when the pointer leaves | off | on, off |
| Hide content in full screen | off | on, off |
| Hidden until hover in full screen | off | on, off |
| Show over the menus | on | on, off |
| Open the menu bar panel in the island | off | on, off |
| Island replaces the menu bar icon | off | on, off |
| Keep awake activity | off | on, off |
| Home section | Controls | any section |
| Shortcut | ⌃⌥⌘I, off | any |

Sources: `Sources/Vorssaint/Core/Defaults.swift`, `Sources/Vorssaint/Core/NotchStrings.swift`.

Full screen is judged per display. A macOS full-screen Space counts, and so does an app that draws its own full screen: a game that raises one borderless window above the menu bar, or an app that fills the display at the normal level and hides the menu bar. A zoomed window under an auto-hidden menu bar does not count. A game covers only the display it runs on. With both full-screen options off, the island stays visible over full-screen apps. `Sources/Vorssaint/Services/Notch/NotchAppFullscreen.swift`, `Sources/Vorssaint/Services/Notch/NotchWindowHost.swift`, `Tests/NotchFullscreenTests.swift`

The open island holds sections: controls, mixer, music, clipboard, captures, files, system, tools, calendar, notifications, timer, camera, downloads, scratchpad, agents and watch, each hideable and reorderable. Up to 3 round quick-access buttons (44 pt) can sit on each side of the island. `Sources/Vorssaint/Services/Notch/NotchSupport.swift`

### Clipboard history

History is off by default. It reads the pasteboard's change count every 0.8 s and prunes by age every hour. It skips copies marked `org.nspasteboard.ConcealedType`, `org.nspasteboard.TransientType` or `org.nspasteboard.AutoGeneratedType`, and copies made while an ignored app is in front. An optional filter drops text that looks like a named credential (password, secret, token, API key, private key or an Authorization header with a value). It reads `org.nspasteboard.source` to name the app that wrote a copy, marks its own writes with that type, and notes copies from Universal Clipboard. `Sources/Vorssaint/Services/Clipboard/ClipboardHistoryService.swift`, `Sources/Vorssaint/Services/Clipboard/ClipboardHistorySupport.swift`

| Setting | Default | Choices |
| --- | --- | --- |
| Enabled | off | on, off |
| Entries kept | 50 | 20, 50, 100, 250, 500, 1,000, 10,000, unlimited |
| Days kept | forever | 1, 7, 30, 90, 365, forever |
| Images and files | on | on, off |
| Filter credentials | off | on, off |
| Layout | list | list, cards |
| Preview item in menu bar | off | on, off; 5 to 50 characters, default 20 |
| Auto clear clipboard | off | after 5 to 3,600 s (default 20), on sleep, display sleep, lock |

Sources: `Sources/Vorssaint/Core/Defaults.swift`.

Pinned entries are kept apart from the count limit. Picking an entry writes it, waits for the window to finish leaving, waits 0.12 s, checks that the target app is still in front and that the clipboard has not changed again, and then posts ⌘V. Remote desktop clients (`com.microsoft.rdc.macos`, `com.microsoft.rdc.mac`) only get the copy, because a synthetic ⌘V arrives there as a bare "v". Without Accessibility the first pick asks for it and later picks only copy. When an app writes a temporary value and puts the old clipboard back within 3 s, the return is not recorded as a new copy. A history request fails after 5 s. Plain-text paste can leave the previous clipboard in place. `Sources/Vorssaint/Services/Clipboard/ClipboardHistoryService.swift`, `Sources/Vorssaint/Services/Clipboard/ClipboardHistorySupport.swift`, `docs/TROUBLESHOOTING.md`, `CHANGELOG.md`

## Under the hood

Vorssaint is one process, an accessory app with no Dock icon. Its preferences live in the `com.vorssaint.utils` defaults domain; the developer build uses `com.vorssaint.utils.dev` and never shares grants with the release. At each normal launch it also reads `~/.config/vorssaint/settings.plist` (or `$XDG_CONFIG_HOME/vorssaint/settings.plist` when that is absolute), whose values win over the stored ones; the app never writes that file on its own. Private data lives under `~/Library/Application Support/com.vorssaint.utils/` with owner-only permissions: clipboard history is `ClipboardHistory.json`, with copied images as PNG files named by UUID beside it. Launch at login uses `SMAppService.mainApp`, and a lost registration is redone at startup. `docs/TROUBLESHOOTING.md`, `Sources/Vorssaint/Core/SettingsBackupSupport.swift`, `Sources/Vorssaint/Services/PrivateFileStore.swift`, `Sources/Vorssaint/Services/LaunchAtLogin.swift`

| Timer or watch | Interval |
| --- | --- |
| Keep awake battery check | 30 s, 5 s tolerance |
| Menu bar countdown | 30 s, 5 s tolerance, only while shown |
| Automation re-evaluation | 0.35 s after a display change, 0.1 s after a power or app change |
| Clipboard change count | 0.8 s |
| Clipboard retention sweep | 1 h, 10 min tolerance |
| Permission polling | 2.5 s while a permission screen is open or a needed grant is missing, 60 s otherwise, off when no feature needs it |
| Mixer HAL listener refresh | 0.2 s |
| Accessibility messaging timeout | 0.35 s for every AX call |
| Healthy-start marker cleared | 20 s after launch |

Sources: `Sources/Vorssaint/Services/KeepAwakeManager.swift`, `Sources/Vorssaint/App/StatusItemController.swift`, `Sources/Vorssaint/Services/Clipboard/ClipboardHistoryService.swift`, `Sources/Vorssaint/Core/FeatureCatalog.swift`, `Sources/Vorssaint/Services/Audio/AppVolumeMixer.swift`, `Sources/Vorssaint/App/AppDelegate.swift`.

Private calls, each looked up at run time so a missing symbol degrades the feature:

| Call | Used for |
| --- | --- |
| `CGSHWCaptureWindowList`, `CGSMainConnectionID` | Window thumbnails, including minimized and other-Space windows |
| `CGSSetSymbolicHotKeyEnabled`, `CGSIsSymbolicHotKeyEnabled`, `CGSGetSymbolicHotKeyValue` | Taking over macOS shortcuts such as ⌘Tab |
| `CGSSpaceCreate`, `CGSSpaceSetAbsoluteLevel`, `CGSAddWindowsToSpaces`, `CGSShowSpaces` and related | The island's own Space |
| `CGSCopySpacesForWindows`, `CGSCopyManagedDisplaySpaces`, `CGSMoveWindowsToManagedSpace` and the `SLSWindowQuery` family | Window inventory across Spaces and activating windows there |
| `_AXUIElementGetWindow`, `_AXUIElementCreateWithRemoteToken` | Matching Accessibility windows to window ids |
| `TCCAccessPreflight` | Checking Screen Recording without a prompt |
| `SACLockScreenImmediate` | Lock screen toggle |
| `IOBluetoothPreferenceSetControllerPowerState` | Bluetooth off during sleep |
| MediaRemote | Now playing in the island and radial menu |

Sources: `Sources/Vorssaint/Services/Switcher/WindowPreviewProvider.swift`, `Sources/Vorssaint/Core/SymbolicHotKeys.swift`, `Sources/Vorssaint/Services/Notch/NotchOverlaySpace.swift`, `Sources/Vorssaint/Services/Switcher/SpaceWindowBridge.swift`, `Sources/Vorssaint/Services/Switcher/AXWindowResolver.swift`, `Sources/Vorssaint/Services/Switcher/WindowServerCaptureQueue.swift`, `Sources/Vorssaint/Services/QuickTools/QuickTogglesService.swift`, `Sources/Vorssaint/Services/Bluetooth/BluetoothSleepService.swift`, `Sources/Vorssaint/Services/Notch/NotchMusicSupport.swift`.

Permissions are asked for when a feature first needs them, and Accessibility and Screen Recording grants are noticed without a relaunch. Accessibility covers the switcher, cleaning mode, pointer movement, pasting from history and the island's notification mirroring. Screen Recording covers thumbnails and window titles. System Audio Recording is asked for when the first tap is built, which happens on the first slider move away from 100% or the first output choice. Notifications cover the keep awake end and battery alerts. The administrator prompt appears when closed lid is first used. `docs/PERMISSIONS.md`, `Sources/Vorssaint/Services/Audio/AppVolumeMixer.swift`

At launch the app sets itself as an accessory app, marks a start under way, applies the first-run feature set (mixer, keep awake and the monitors; no switcher, no island, no clipboard history), restores displays left dimmed or off, gives back any macOS shortcut a previous run left switched off (keeping those the switcher is about to take again), registers the keep awake hotkey, restores lid sleep if the marker is set, then resumes a saved session or starts one at launch. If the previous start never reached 20 s, optional windows are skipped. `Sources/Vorssaint/App/AppDelegate.swift`, `Sources/Vorssaint/Core/FeaturePresets.swift`

At quit it stops the island, restores display brightness, suspends every event tap and the switcher, tears down all mixer taps so apps play directly again, gives back every macOS shortcut it took, flushes clipboard history, and ends keep awake with the "quit" reason, which keeps the saved session and restores lid sleep synchronously. After a crash nothing restores anything until the next launch: lid sleep, dimmed displays and taken shortcuts are each repaired from their markers then. `Sources/Vorssaint/App/AppDelegate.swift`, `Sources/Vorssaint/Services/KeepAwakeManager.swift`, `Sources/Vorssaint/Services/SystemShortcutTakeover.swift`

## Left out of bip

- Fan control sets manual fan speeds and curves.
- The system monitor and menu bar readouts show CPU, GPU, memory, temperatures, network, disk, power and alerts.
- Screenshots, text recognition, QR scanning and the color picker capture the screen.
- The screen recorder and its video editor record and export video and GIFs.
- The radial menu opens a wheel of apps and actions around the pointer.
- Text snippets expand triggers and offer a snippet library.
- The mouse tools cover smooth and linear scrolling, scroll direction, acceleration, side buttons, middle click, button shortcuts, click debounce and focus follows mouse.
- The keyboard tools are key debounce and the super key.
- Window layout covers snapping, edge gestures, the maximizer and fixed Space order.
- Dock preview and Dock click actions act on Dock icons.
- Quit protection guards ⌘Q and ⌘W, and quit on close quits apps with no windows left.
- The file shelf and the Finder tools (cut and paste, rename, new file) handle files.
- The command bar is Vorssaint's launcher; bip's own palette replaces it.
- Brightness, extra XDR brightness and Bluetooth on sleep control displays and radios.
- The uninstaller, cleaner, Homebrew manager, app updates, port manager and disk image installer manage apps.
- Scratchpad, wallpaper, camera preview and media tools are standalone utilities.
- The island's extras are lyrics, the equalizer, calendar, notification mirroring, timer and pomodoro, watch, the mascot and AI agent usage.

## Not verified

With "take over" off, which is the default, the switcher's tap still listens for ⌘Tab, while the source says the Dock's ⌘Tab is a symbolic hotkey the tap cannot swallow. I could not tell from the code which of the two answers ⌘Tab in that state on current macOS.

In cleaning mode with the screen kept visible, the overlay panels still span each display but are transparent. Whether clicks on the transparent area reach the apps behind was not checked.

Cleaning mode drops system-defined events, including the power key's, but whether the power button and Touch ID are actually blocked was not checked.

`docs/PERMISSIONS.md` says declining the administrator rule keeps closed lid working with a password prompt each time. The code instead turns the closed-lid preference off after a failed or declined install, and uses a password prompt only to restore sleep. I followed the code.

Where focus goes after the menu bar panel closes was not traced; the panel is an application-defined popover in an accessory app.

The clipboard window's own keys (Return, ⌘Return, number keys) were not read; only the click behavior and the paste sequence were.

Whether a click on the closed island opens it with keyboard focus, and what trackpad gestures on the island do, were not traced.

The source revision's changelog has an Unreleased section, so some behavior here may be newer than the installed 3.4.7.
