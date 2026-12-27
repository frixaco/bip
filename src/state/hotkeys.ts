import { capabilities, profile } from "./profile";

export type HotkeyConflict = {
  action: string;
  chord: string;
  reason: string;
};

export type ShortcutAction = {
  id: string;
  label: string;
  shortcut?: string;
};

type ConflictSource = {
  hotkeyConflicts?: readonly HotkeyConflict[];
  bindings?: readonly string[];
  shortcutError?: string;
  values?: { hotkeys?: Record<string, string> };
};

const KEY_ALIASES: Record<string, string> = {
  " ": "space",
  space: "space",
  spacebar: "space",
  enter: "enter",
  return: "enter",
  numpadenter: "enter",
  tab: "tab",
  backspace: "backspace",
  delete: "delete",
  esc: "escape",
  escape: "escape",
  up: "up",
  down: "down",
  left: "left",
  right: "right",
  arrowup: "up",
  arrowdown: "down",
  arrowleft: "left",
  arrowright: "right",
  comma: ",",
  period: ".",
  minus: "-",
  plus: "=",
  equal: "=",
  slash: "/",
  backslash: "\\",
  bracketleft: "[",
  bracketright: "]",
  semicolon: ";",
  quote: "'",
  backquote: "`",
};

const MOD_ORDER: Record<string, number> = {
  ctrl: 0,
  alt: 1,
  shift: 2,
  cmd: 3,
};

/**
 * Canonicalize any config or NSH keystroke spelling (e.g. `"cmd+shift+c"`,
 * `"shift+mod+c"`, `"Command+Shift+KeyC"`, `"opt+return"`) into a single
 * comparable chord key (`"shift+cmd+c"`, `"alt+enter"`).
 */
export function canonicalChord(raw: string): string {
  const parts = raw
    .trim()
    .toLowerCase()
    .split("+")
    .map(part => part.trim())
    .filter(Boolean);
  if (parts.length === 0) return "";

  let rawKey = parts.pop()!;
  if (/^key[a-z]$/.test(rawKey)) rawKey = rawKey.slice(3);
  else if (/^digit[0-9]$/.test(rawKey)) rawKey = rawKey.slice(5);
  const key = KEY_ALIASES[rawKey] ?? rawKey;

  const mods: string[] = [];
  const modKey = capabilities().modifierStyle === "mac" ? "cmd" : "ctrl";
  for (const part of parts) {
    let mod = part;
    if (part === "mod") mod = modKey;
    else if (part === "command" || part === "meta" || part === "super" || part === "win") mod = "cmd";
    else if (part === "control") mod = "ctrl";
    else if (part === "option" || part === "opt") mod = "alt";
    if (!mods.includes(mod)) mods.push(mod);
  }
  mods.sort((a, b) => (MOD_ORDER[a] ?? 9) - (MOD_ORDER[b] ?? 9));
  return [...mods, key].join("+");
}

/**
 * Return the set of canonical chords currently claimed in `[hotkeys]`.
 */
export function claimedChords(hotkeys?: Record<string, string>): Set<string> {
  const table = hotkeys ?? profile()?.values.hotkeys ?? {};
  const claimed = new Set<string>();
  for (const [chord, action] of Object.entries(table)) {
    if (!action || !action.trim()) continue;
    const normalized = canonicalChord(chord);
    if (normalized) claimed.add(normalized);
  }
  return claimed;
}

/**
 * Returns true if `chord` collides with any active global binding in `[hotkeys]`.
 */
export function isClaimedByGlobalHotkey(
  chord?: string | null,
  hotkeys?: Record<string, string>,
): boolean {
  if (!chord) return false;
  const normalized = canonicalChord(chord);
  if (!normalized) return false;
  return claimedChords(hotkeys).has(normalized);
}

/**
 * Structured hotkey registration conflicts reported by the kernel.
 * Falls back to parsing `bindings` / `shortcutError` strings when `hotkeyConflicts`
 * is absent (for example in older snapshots or test mocks).
 */
export function hotkeyConflicts(source?: ConflictSource | null): HotkeyConflict[] {
  const state = (source === undefined ? profile() : source) as ConflictSource | undefined | null;
  if (!state) return [];

  const structured = state.hotkeyConflicts;
  if (Array.isArray(structured) && structured.length > 0) {
    const seen = new Set<string>();
    const deduped: HotkeyConflict[] = [];
    for (const item of structured) {
      const chord = (item.chord ?? "").trim();
      const reason = (item.reason ?? "").trim();
      if (!chord && !reason) continue;
      const dedupeKey = `${chord ? canonicalChord(chord) : ""}\0${reason}`;
      if (seen.has(dedupeKey)) continue;
      seen.add(dedupeKey);
      deduped.push({ action: item.action ?? "", chord, reason });
    }
    return deduped;
  }

  const hotkeys = state.values?.hotkeys ?? {};
  const rawMessages: string[] = [...(state.bindings ?? [])];
  if (state.shortcutError && !rawMessages.includes(state.shortcutError)) {
    rawMessages.unshift(state.shortcutError);
  }

  const seen = new Set<string>();
  const conflicts: HotkeyConflict[] = [];
  for (const entry of rawMessages) {
    const trimmed = entry.trim();
    if (!trimmed) continue;
    const sep = trimmed.indexOf(": ");
    if (sep <= 0) {
      const dedupeKey = `\0${trimmed}`;
      if (seen.has(dedupeKey)) continue;
      seen.add(dedupeKey);
      conflicts.push({ action: "", chord: "", reason: trimmed });
      continue;
    }
    const chord = trimmed.slice(0, sep).trim();
    const reason = trimmed.slice(sep + 2).trim();
    if (!chord || !reason) continue;
    const dedupeKey = `${canonicalChord(chord)}\0${reason}`;
    if (seen.has(dedupeKey)) continue;
    seen.add(dedupeKey);

    const direct = hotkeys[chord];
    const matched =
      direct ??
      Object.entries(hotkeys).find(([k]) => canonicalChord(k) === canonicalChord(chord))?.[1] ??
      "";
    conflicts.push({ action: matched, chord, reason });
  }
  return conflicts;
}

/**
 * Suppress shortcuts on built-in `⌘K` actions whenever `[hotkeys]` claims the
 * same chord. The action remains available inside the `⌘K` panel, without a
 * conflicting keyboard shortcut.
 */
export function suppressConflictingActions<T extends ShortcutAction>(
  items: readonly T[],
  hotkeys?: Record<string, string>,
): T[] {
  const claimed = claimedChords(hotkeys);
  if (claimed.size === 0) return items.map(item => ({ ...item }));
  return items.map(item => {
    if (!item.shortcut) return { ...item };
    if (claimed.has(canonicalChord(item.shortcut))) {
      return { ...item, shortcut: undefined };
    }
    return { ...item };
  });
}
