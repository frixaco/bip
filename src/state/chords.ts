import type { KeyEvent } from "nsh";
import { canonicalChord } from "./hotkeys";
import { capabilities } from "./profile";

const MODIFIER_ONLY_KEYS = new Set([
  "shift", "control", "ctrl", "alt", "option", "meta", "super", "command", "cmd",
  "capslock", "fn", "fnlock", "hyper", "numlock", "scrolllock", "symbol", "dead", "unidentified",
]);

const CODE_MAP: Record<string, string> = {
  Space: "space",
  Enter: "enter",
  NumpadEnter: "enter",
  Tab: "tab",
  Backspace: "backspace",
  Delete: "delete",
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
  Comma: ",",
  Period: ".",
  Minus: "-",
  Equal: "=",
  Slash: "/",
  Backslash: "\\",
  BracketLeft: "[",
  BracketRight: "]",
  Semicolon: ";",
  Quote: "'",
  Backquote: "`",
};

const KEY_MAP: Record<string, string> = {
  " ": "space",
  space: "space",
  spacebar: "space",
  enter: "enter",
  return: "enter",
  numpadenter: "enter",
  tab: "tab",
  backspace: "backspace",
  delete: "delete",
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

const DISPLAY_KEYS_MAC: Record<string, string> = {
  cmd: "⌘",
  command: "⌘",
  meta: "⌘",
  super: "⌘",
  ctrl: "⌃",
  control: "⌃",
  alt: "⌥",
  opt: "⌥",
  option: "⌥",
  shift: "⇧",
  space: "Space",
  enter: "↵",
  return: "↵",
  tab: "⇥",
  esc: "Esc",
  escape: "Esc",
  up: "↑",
  down: "↓",
  left: "←",
  right: "→",
  backspace: "⌫",
  delete: "⌦",
};

const DISPLAY_KEYS_WIN: Record<string, string> = {
  ...DISPLAY_KEYS_MAC,
  cmd: "Win",
  command: "Win",
  meta: "Win",
  super: "Win",
  win: "Win",
  ctrl: "Ctrl",
  control: "Ctrl",
  alt: "Alt",
  opt: "Alt",
  option: "Alt",
  shift: "Shift",
  enter: "Enter",
  return: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Del",
};

export function normalizeChord(raw: string): string {
  return canonicalChord(raw);
}

export function formatChordParts(raw: string): string[] {
  const normalized = normalizeChord(raw);
  if (!normalized) return [];
  const table = capabilities().modifierStyle === "mac" ? DISPLAY_KEYS_MAC : DISPLAY_KEYS_WIN;
  return normalized.split("+").map(part => table[part] ?? part.toUpperCase());
}

export function keyEventToChord(
  e: KeyEvent,
): { chord?: string; cancelled?: boolean; cleared?: boolean; error?: string } {
  const rawKey = (e.key || "").trim();
  const lowerKey = rawKey.toLowerCase();
  const code = e.code || "";
  const mods: string[] = [];
  if (e.modifiers.control) mods.push("ctrl");
  if (e.modifiers.alt) mods.push("alt");
  if (e.modifiers.shift) mods.push("shift");
  if (e.modifiers.platform) mods.push("cmd");

  if ((lowerKey === "escape" || code === "Escape") && mods.length === 0) {
    return { cancelled: true };
  }
  if ((lowerKey === "backspace" || lowerKey === "delete" || code === "Backspace" || code === "Delete") && mods.length === 0) {
    return { cleared: true };
  }
  if (MODIFIER_ONLY_KEYS.has(lowerKey) || /^(Shift|Control|Alt|Meta)(Left|Right)$/.test(code)) {
    return {};
  }

  let key = "";
  if (code in CODE_MAP) key = CODE_MAP[code];
  else if (/^Key[A-Z]$/.test(code)) key = code.slice(3).toLowerCase();
  else if (/^Digit[0-9]$/.test(code)) key = code.slice(5);
  else if (/^F([1-9]|1[0-9]|20)$/.test(code)) key = code.toLowerCase();
  else if (lowerKey in KEY_MAP) key = KEY_MAP[lowerKey];
  else if (/^f([1-9]|1[0-9]|20)$/.test(lowerKey)) key = lowerKey;
  else if (e.key === " ") key = "space";
  else if (lowerKey.length === 1 && !/\s/.test(lowerKey)) key = lowerKey;

  if (!key) return { error: "Unsupported key. Try a letter, number, Space, or function key." };
  const isFunctionKey = /^f([1-9]|1[0-9]|20)$/.test(key);
  const hasPrimaryModifier = mods.some(m => m === "cmd" || m === "alt" || m === "ctrl");
  if (!hasPrimaryModifier && !isFunctionKey) {
    const modHint = capabilities().modifierStyle === "mac" ? "⌘, ⌥, or ⌃" : "Ctrl, Alt, or Win";
    return { error: `Include a modifier key (${modHint}) or use a function key.` };
  }
  const chord = [...mods, key].join("+");
  if (capabilities().supportsSwitcher && (chord === "cmd+tab" || chord === "shift+cmd+tab")) {
    return { error: "⌘Tab is reserved for the App Switcher." };
  }
  return { chord };
}

/**
 * Encode a filesystem path (POSIX, Windows drive path, or Windows UNC share)
 * as a valid RFC 8089 `file://` URI for Quicklinks.
 */
export function encodeFileQuicklink(path: string): string {
  const trimmed = path.trim();
  if (!trimmed) return "";

  // Windows UNC path: \\server\share\path or //server/share/path
  if (/^(?:\\\\|\/\/)[^\\/]+/.test(trimmed)) {
    const withoutPrefix = trimmed.slice(2);
    const parts = withoutPrefix.split(/[\\/]/);
    const host = parts[0] ?? "";
    const rest = parts.slice(1).map(encodeURIComponent).join("/");
    return rest ? `file://${host}/${rest}` : `file://${host}`;
  }

  // Windows drive path: C:\foo\bar or C:/foo/bar
  const driveMatch = trimmed.match(/^([A-Za-z]):(?:[\\/](.*))?$/);
  if (driveMatch) {
    const drive = driveMatch[1];
    const rest = driveMatch[2] ?? "";
    if (!rest) return `file:///${drive}:/`;
    const encoded = rest.split(/[\\/]/).map(encodeURIComponent).join("/");
    return `file:///${drive}:/${encoded}`;
  }

  // POSIX path: /Users/me/file.txt
  return `file://${trimmed.split("/").map(encodeURIComponent).join("/")}`;
}
