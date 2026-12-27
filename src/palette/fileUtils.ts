import type { ResultRow } from "bip-native";
import { ICON_PATHS, type IconName } from "../ui";

export function matchesUpdateQuery(raw: string): boolean {
  const q = raw.trim().toLowerCase();
  if (q.length < 3) return false;
  return q.includes("update") || q.includes("restart") || q.includes("patch")
    || "update".startsWith(q) || "restart".startsWith(q);
}

export function formatUpdateBadge(update: { kind?: string; version: string; build?: number | null }): string {
  if (update.kind === "package" && update.build != null) return `Patch #${update.build}`;
  const v = update.version.trim();
  return v.startsWith("v") ? v : `v${v}`;
}

export function fileSize(bytes?: number) {
  if (bytes == null) return;
  if (bytes < 1000) return `${bytes} ${bytes === 1 ? "byte" : "bytes"}`;
  const units = ["KB", "MB", "GB", "TB", "PB", "EB"];
  let size = bytes / 1000;
  let unit = 0;
  while (size >= 999.95 && unit < units.length - 1) {
    size /= 1000;
    unit++;
  }
  return `${Number(size.toFixed(1))} ${units[unit]}`;
}

export function scopeName(root: string) {
  const trimmed = root.replace(/[/\\]+$/, "");
  if (trimmed === "~") return "Home";
  return trimmed.split(/[/\\]/).at(-1) || trimmed;
}

function homePrefix(target: string): string | null {
  const match = target.match(/^(\/(?:Users|home|var\/home)\/[^/]+|\/root|[A-Za-z]:\/Users\/[^/]+)(?=\/|$)/);
  return match ? match[1] : null;
}

export function matchesRoot(target: string, root: string) {
  if (root === "all") return true;
  const slashTarget = target.replace(/\\/g, "/");
  const slashRoot = root.replace(/\\/g, "/");
  const normTarget = slashTarget.replace(/\/+$/, "") || (slashTarget.startsWith("/") ? "/" : slashTarget);
  const normRoot = slashRoot.replace(/\/+$/, "") || (slashRoot.startsWith("/") ? "/" : slashRoot);
  if (normRoot === "~" || normRoot.startsWith("~/")) {
    if (normTarget === "~" || normTarget.startsWith("~/")) {
      return normTarget === normRoot || normTarget.startsWith(`${normRoot}/`);
    }
    const home = homePrefix(normTarget);
    if (!home) return false;
    const expanded = normRoot === "~" ? home : `${home}/${normRoot.slice(2)}`;
    return normTarget === expanded || normTarget.startsWith(`${expanded}/`);
  }
  if (normRoot === "/") return normTarget.startsWith("/");
  return normTarget === normRoot || normTarget.startsWith(`${normRoot}/`);
}

export type ScriptIconSpec =
  | { kind: "image"; src: string }
  | { kind: "emoji"; text: string }
  | { kind: "icon"; name: IconName };

const SCRIPT_ICON_ALIASES: Record<string, IconName> = {
  network: "globe",
  internet: "globe",
  web: "globe",
  safari: "globe",
  browser: "globe",
  rocket: "sparkles",
  wand: "sparkles",
  magic: "sparkles",
  star: "star",
  shell: "terminal",
  script: "terminal",
  code: "terminal",
  command: "keyboard",
  shortcut: "keyboard",
  gearshape: "gear",
  cog: "gear",
  settings: "gear",
  wrench: "gear",
  hammer: "gear",
  doc: "file",
  document: "file",
  note: "file",
  directory: "folder",
  bolt: "power",
  flash: "power",
  bell: "alert",
  warning: "alert",
  clock: "refresh",
  timer: "refresh",
  sync: "refresh",
  speaker: "volume",
  audio: "volume",
  music: "volume",
  photo: "image",
  picture: "image",
  camera: "image",
  envelope: "mail",
  email: "mail",
  magnifyingglass: "search",
  find: "search",
  link: "link",
  chain: "link",
  trash: "trash",
  delete: "trash",
  pencil: "edit",
  clip: "clipboard",
  calc: "calculator",
  math: "calculator",
  cup: "coffee",
  awake: "coffee",
  shield: "lock",
  key: "lock",
  questionmark: "help",
  info: "info",
  eye: "eye",
  preview: "eye",
  play: "play",
  run: "play",
  stop: "stop",
  plus: "plus",
  minus: "minus",
  checkmark: "check",
  xmark: "x",
  arrow: "external-link",
  download: "download",
  share: "share",
  square: "grid",
  puzzlepiece: "puzzle",
  paintbrush: "palette",
  color: "palette",
  sun: "sun",
  moon: "moon",
  slider: "sliders",
  pin: "pin",
  number: "hash",
  tag: "hash",
};

const IMAGE_EXT_RE = /\.(png|jpe?g|webp|svg|icns|gif|ico)$/i;

export function resolveScriptIcon(raw?: string | null): ScriptIconSpec | null {
  const icon = raw?.trim();
  if (!icon) return null;
  if (icon.startsWith("data:image/") || icon.startsWith("/") || icon.includes("/") || IMAGE_EXT_RE.test(icon)) {
    return { kind: "image", src: icon };
  }
  if (/[^\x00-\x7F]/.test(icon)) {
    return { kind: "emoji", text: icon };
  }
  const lower = icon.toLowerCase();
  if (lower in ICON_PATHS) {
    return { kind: "icon", name: lower as IconName };
  }
  if (lower in SCRIPT_ICON_ALIASES) {
    return { kind: "icon", name: SCRIPT_ICON_ALIASES[lower] };
  }
  const base = lower.split(/[._-]/)[0];
  if (base in ICON_PATHS) {
    return { kind: "icon", name: base as IconName };
  }
  if (base in SCRIPT_ICON_ALIASES) {
    return { kind: "icon", name: SCRIPT_ICON_ALIASES[base] };
  }
  return { kind: "icon", name: "terminal" };
}

export function recentQuery(item: ResultRow) {
  const suffix = ` = ${item.target}`;
  return item.target && item.label.endsWith(suffix)
    ? item.label.slice(0, -suffix.length)
    : item.label;
}
