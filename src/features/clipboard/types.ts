import { capabilities } from "../../state/profile";
import type { DropdownOption, IconName, ShortcutHint } from "../../ui";

export type Status = {
  enabled: boolean;
  consented: boolean;
  always_allowed: boolean;
  running: boolean;
  warning: string | null;
  bytes: number;
};

export type Entry = {
  id: number;
  kind: string;
  preview: string;
  image: string | null;
  files: string[];
  name: string;
  has_png: boolean;
  missing: boolean;
  pinned: boolean;
  copied_at: number;
  source?: string | null;
};

export type Draft = { id: number; action: "edit" | "rename"; value: string };

export const FILTER_OPTIONS: DropdownOption[] = [
  { value: "all", label: "All Types" },
  { value: "text", label: "Text" },
  { value: "link", label: "Links" },
  { value: "email", label: "Emails" },
  { value: "image", label: "Images" },
  { value: "color", label: "Colors" },
  { value: "files", label: "Files" },
];

export const KINDS: Record<string, string> = {
  "": "All Types",
  text: "Text",
  link: "Links",
  email: "Emails",
  image: "Images",
  color: "Colors",
  files: "Files",
};

export const RANGES: Record<string, string> = {
  "5m": "Last 5 Minutes",
  "15m": "Last 15 Minutes",
  "30m": "Last 30 Minutes",
  "1h": "Last Hour",
  "24h": "Last 24 Hours",
};

export const CLIPBOARD_SHORTCUTS: readonly ShortcutHint[] = [
  { label: "Paste entry", keys: "↵" },
  { label: "Copy entry", keys: "⌘↵" },
  { label: "Paste as plain text", keys: "⌃⌘↵" },
  { label: "Paste and keep open", keys: "⌥↵" },
  { label: "Actions menu", keys: "⌘K" },
  { label: "Filter by type", keys: "⌘P" },
  { label: "Pin / Unpin", keys: "⌘." },
  { label: "Delete entry", keys: "⌃X" },
  { label: "Back", keys: "Esc" },
];

export const filterAction = { id: "filter", label: "Filter by Type…", shortcut: "mod+p" };
export const refreshAction = { id: "refresh", label: "Check Again", shortcut: "mod+r" };

export function kindIcon(kind: string): IconName {
  switch (kind) {
    case "files": return "file";
    case "link": return "link";
    case "email": return "mail";
    case "image": return "image";
    case "color": return "palette";
    default: return "clipboard";
  }
}

export function entryLabel(entry: Entry): string {
  if (entry.name) return entry.name;
  if (entry.kind === "files") {
    if (entry.files.length > 1) {
      const first = entry.files[0]?.split(/[/\\]/).at(-1) ?? "";
      return `${entry.files.length} Files · ${first}`;
    }
    return entry.files[0]?.split(/[/\\]/).at(-1) || "File";
  }
  if (entry.kind === "image") return `Image · ${formatTime(entry.copied_at)}`;
  return entry.preview.trim().replace(/\s+/g, " ") || "Whitespace";
}

export function formatTime(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  return `${hh}:${mm}`;
}

export function formatCopied(unixSeconds: number, nowMs = Date.now()): string {
  const date = new Date(unixSeconds * 1000);
  const now = new Date(nowMs);
  const sameDay = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  const time = formatTime(unixSeconds);
  if (sameDay(date, now)) return `Today, ${time}`;
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (sameDay(date, yesterday)) return `Yesterday, ${time}`;
  return `${date.toLocaleDateString(undefined, { month: "short", day: "numeric" })}, ${time}`;
}

export function relativeAge(unixSeconds: number, nowMs = Date.now()): string {
  const diff = Math.max(0, Math.floor(nowMs / 1000) - unixSeconds);
  if (diff < 60) return "now";
  if (diff < 3600) return `${Math.floor(diff / 60)}m`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h`;
  if (diff < 604800) return `${Math.floor(diff / 86400)}d`;
  return new Date(unixSeconds * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

export function entryGroup(entry: Entry, nowMs = Date.now()): string {
  if (entry.pinned) return "Pinned";
  const date = new Date(entry.copied_at * 1000);
  const now = new Date(nowMs);
  if (date.getFullYear() === now.getFullYear() && date.getMonth() === now.getMonth() && date.getDate() === now.getDate()) {
    return "Today";
  }
  return "Earlier";
}

export function formatMeta(entry: Entry): string {
  switch (entry.kind) {
    case "files":
      return `${entry.files.length} ${entry.files.length === 1 ? "File" : "Files"}`;
    case "image":
      return entry.has_png ? "Image · PNG" : "Image";
    case "color":
      return "Color";
    case "link":
      return `Link · ${entry.preview.trim().length} chars`;
    case "email":
      return "Email";
    default: {
      const len = entry.preview.length;
      return `Plain Text · ${len} ${len === 1 ? "char" : "chars"}`;
    }
  }
}

const GENERIC_BUNDLE_SEGMENTS = new Set(["app", "client", "desktop", "helper", "macos", "main", "ui"]);

export function hexColor(value: string): string | null {
  const trimmed = value.trim();
  if (!trimmed.startsWith("#")) return null;
  const hex = trimmed.slice(1);
  if (![3, 4, 6, 8].includes(hex.length)) return null;
  return /^[0-9a-fA-F]+$/.test(hex) ? trimmed : null;
}

function formatSource(source: string): string {
  const trimmed = source.trim().replace(/\.exe$/i, "");
  if (!trimmed) return "";
  if (!trimmed.includes(".") || /\s/.test(trimmed)) {
    return trimmed === trimmed.toLowerCase() ? trimmed[0].toUpperCase() + trimmed.slice(1) : trimmed;
  }
  const parts = trimmed.split(".").filter(Boolean);
  if (parts.length < 2) return trimmed;
  let pick = parts.at(-1)!;
  if (GENERIC_BUNDLE_SEGMENTS.has(pick.toLowerCase()) && parts.length >= 3) {
    pick = parts.at(-2)!;
  }
  return pick === pick.toLowerCase() ? pick[0].toUpperCase() + pick.slice(1) : pick;
}

export function sourceMeta(entry: Entry): string {
  const formatted = entry.source ? formatSource(entry.source) : "";
  if (formatted) return formatted;
  if (entry.kind === "files") return capabilities().fileManagerName;
  return "Clipboard";
}
