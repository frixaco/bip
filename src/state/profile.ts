import { signal } from "nsh";
import { Application } from "nsh/desktop";
import { Bip, Extensions, type ExtensionInfo, type ResultRow } from "bip-native";
import { applyTheme } from "./theme";

export type ExtensionWidgetMeta = {
  id: string;
  title: string;
  surfaces: string[];
  launcherSpan: number;
  islandSize: "half" | "full" | string;
};

export type ExtensionSettingMeta = {
  key: string;
  title: string;
  kind: "bool" | "string" | "choice" | "secret" | string;
  description?: string | null;
  options?: string[];
  placeholder?: string | null;
  defaultValue?: unknown;
  value?: unknown;
  hasSecret?: boolean;
};

export type ExtensionVerifyResult = {
  ok: boolean;
  name?: string | null;
  title?: string | null;
  permissions: string[];
  entries: number;
  error?: string | null;
};

export type GuestExtension = ExtensionInfo & {
  version?: string | null;
  installed?: boolean;
  source?: string;
  canUpdate?: boolean;
  widgets?: ExtensionWidgetMeta[];
  settings?: ExtensionSettingMeta[];
};

export type ExtensionCardAction = { id: string; label: string; shortcut?: string };

export type PlatformCapabilities = {
  os: "macos" | "windows" | "linux";
  configDisplayDir: string;
  fileManagerName: string;
  trashName: string;
  settingsAppName: string;
  modifierStyle: "mac" | "windows";
  audioMaxVolume: number;
  supportsSwitcher: boolean;
  supportsIsland: boolean;
  supportsPermissionsPane: boolean;
  supportsAccessibilityPrompt: boolean;
  supportsScreenRecordingPrompt: boolean;
  supportsAudioRecordingPrompt: boolean;
  supportsPasteboardPermission: boolean;
  supportsQuickLook: boolean;
  supportsPackageContents: boolean;
  supportsHaptics: boolean;
  supportsLidSetup: boolean;
  supportsThermalGuard: boolean;
  supportsTranslation: boolean;
};

export const DEFAULT_CAPABILITIES: PlatformCapabilities = {
  os: "macos",
  configDisplayDir: "~/.config/bip",
  fileManagerName: "Finder",
  trashName: "Trash",
  settingsAppName: "System Settings",
  modifierStyle: "mac",
  audioMaxVolume: 200,
  supportsSwitcher: true,
  supportsIsland: true,
  supportsPermissionsPane: true,
  supportsAccessibilityPrompt: true,
  supportsScreenRecordingPrompt: true,
  supportsAudioRecordingPrompt: true,
  supportsPasteboardPermission: true,
  supportsQuickLook: true,
  supportsPackageContents: true,
  supportsHaptics: true,
  supportsLidSetup: true,
  supportsThermalGuard: true,
  supportsTranslation: true,
};

type Profile = {
  files: boolean;
  sites: Record<string, string>;
  currency: string;
  capabilities?: Partial<PlatformCapabilities>;
  shortcutError?: string;
  hotkeyConflicts?: { action: string; chord: string; reason: string }[];
  needsAccessibility?: boolean;
  mediaKeyError?: string;
  switcherError?: string;
  screenAccess?: boolean;
  audioAccess?: boolean;
  reduceTransparency?: boolean;
  warning?: string;
  headphones?: { enabled: boolean; pending: boolean; warning?: string };
  bindings: string[];
  sources: Record<string, string>;
  values: {
    launcher?: { reopen_within?: string; widgets?: string[][]; widgets_hidden?: boolean };
    files?: { roots?: string[]; hidden?: boolean; enter?: string };
    clipboard?: { keep?: string };
    switcher?: { enabled?: boolean; window_pictures?: boolean; hide_apps_without_windows?: string };
    window_access?: Record<string, boolean>;
    keep_awake?: {
      display_may_sleep?: boolean;
      lid_closed?: boolean;
      display_off_when_lid_closed?: boolean;
      stop_at_battery?: number;
      stop_when_hot?: boolean;
      start_on_power?: boolean;
      start_on_external_display?: boolean;
      start_with_apps?: string[];
      match?: string;
      unplug_delay?: string;
      pause_while_locked?: boolean;
      start_at_launch?: boolean;
      move_pointer?: boolean;
      pointer_interval?: string;
    };
    island?: {
      enabled?: boolean;
      open_on?: string;
      media_keys?: boolean;
      haptics?: boolean;
      full_screen?: string;
      modules?: string[];
      show_awake?: boolean;
      show_servers?: boolean;
      show_shelf?: boolean;
      show_media_hud?: boolean;
    };
    calculator?: { currency?: string };
    aliases?: Record<string, string>;
    hotkeys?: Record<string, string>;
    quicklinks?: Record<string, string>;
    hidden?: Record<string, boolean>;
    web_search?: { with?: string };
    updates?: { mode?: string; feed_url?: string; check_interval_hours?: number };
    mixer?: { allow_excluded?: string[] };
  };
};

export const profile = signal<Profile>();
export const capabilities = (): PlatformCapabilities => ({
  ...DEFAULT_CAPABILITIES,
  ...(profile()?.capabilities ?? {}),
});
export const configPathFor = (relative: string): string => {
  const base = capabilities().configDisplayDir;
  const sep = base.includes("\\") ? "\\" : "/";
  const normalized = sep === "\\" ? relative.replace(/\//g, "\\") : relative;
  return `${base}${sep}${normalized}`;
};
export const guests = signal<GuestExtension[]>([]);
export const cardActions = signal<Record<string, ExtensionCardAction[]>>({});
export const fileRevision = signal(0);
export const message = signal("");
export const assignment = signal<ResultRow>();
export const section = signal("");
export const defaultWidgets = [["ai-usage/limits:8", "keep-awake:4"]];
export const widgets = () => profile()?.values.launcher?.widgets ?? defaultWidgets;

export function extensionWidgets(surface: "launcher" | "island"): Array<{
  id: string;
  title: string;
  extensionName: string;
  extensionTitle: string;
  islandSize: "half" | "full";
  launcherSpan: number;
}> {
  const out: Array<{
    id: string;
    title: string;
    extensionName: string;
    extensionTitle: string;
    islandSize: "half" | "full";
    launcherSpan: number;
  }> = [];
  const seen = new Set<string>();
  for (const g of guests()) {
    if (Array.isArray(g.widgets) && g.widgets.length > 0) {
      for (const w of g.widgets) {
        if (!w.surfaces.includes(surface)) continue;
        const id = w.id.includes("/") ? w.id : `${g.name}/${w.id}`;
        if (seen.has(id)) continue;
        seen.add(id);
        out.push({
          id,
          title: w.title || g.title,
          extensionName: g.name,
          extensionTitle: g.title,
          islandSize: w.islandSize === "full" ? "full" : "half",
          launcherSpan: Number.isFinite(w.launcherSpan) && w.launcherSpan > 0 ? w.launcherSpan : 6,
        });
      }
    }
    const legacy = g[surface] ?? [];
    for (const raw of legacy) {
      const id = raw.includes("/") ? raw : `${g.name}/${raw}`;
      if (seen.has(id)) continue;
      seen.add(id);
      out.push({
        id,
        title: legacy.length === 1 ? g.title : `${g.title} · ${id.split("/")[1] ?? id}`,
        extensionName: g.name,
        extensionTitle: g.title,
        islandSize: "half",
        launcherSpan: 6,
      });
    }
  }
  return out;
}

export type DisplayBounds = {
  origin: { x: number; y: number };
  size: { width: number; height: number };
};

export type DisplayLike = {
  primary?: boolean;
  bounds: DisplayBounds;
  visibleBounds: DisplayBounds;
};

export function parseDurationMs(value: string | undefined, fallbackMs = 30_000): number {
  if (typeof value !== "string") return fallbackMs;
  const match = value.trim().toLowerCase().match(/^(\d+)\s*(ms|s|m|h|d)$/);
  if (!match) return fallbackMs;
  const units: Record<string, number> = { ms: 1, s: 1000, m: 60_000, h: 3_600_000, d: 86_400_000 };
  const ms = Number(match[1]) * units[match[2]];
  return Number.isFinite(ms) ? ms : fallbackMs;
}

export function displayForPointer<T extends DisplayLike>(
  all: readonly T[],
  pt: { x: number; y: number } | null | undefined,
): T | undefined {
  if (!all.length) return undefined;
  if (pt && Number.isFinite(pt.x) && Number.isFinite(pt.y)) {
    const inside = all.find(d => {
      const { origin, size: bounds } = d.bounds;
      return pt.x >= origin.x && pt.x < origin.x + bounds.width &&
        pt.y >= origin.y && pt.y < origin.y + bounds.height;
    });
    if (inside) return inside;
    const onEdge = all.find(d => {
      const { origin, size: bounds } = d.bounds;
      return pt.x >= origin.x && pt.x <= origin.x + bounds.width &&
        pt.y >= origin.y && pt.y <= origin.y + bounds.height;
    });
    if (onEdge) return onEdge;
  }
  return all.find(d => d.primary) ?? all[0];
}

export function paletteOrigin(
  area: DisplayBounds | undefined,
  windowSize: { width: number; height: number },
): { x: number; y: number } | "center" {
  if (!area) return "center";
  const x = Math.round(area.origin.x + Math.max(0, (area.size.width - windowSize.width) / 2));
  const maxY = Math.max(area.origin.y, area.origin.y + area.size.height - windowSize.height);
  const y = Math.round(Math.min(area.origin.y + area.size.height * 0.18, maxY));
  return { x, y };
}

export function quit() {
  try {
    Bip.prepareQuit();
    Application.quit();
  } catch (e) { message.set(String(e)); }
}

// Order file saves with watcher events, including rapid successive changes to one setting.
let pending: Promise<unknown> = Promise.resolve();
let saving: Promise<boolean> | undefined;

export async function flushProfileChanges() {
  // Rebinding a shortcut can queue a second edit after the first one resolves.
  while (saving) {
    if (!(await saving)) throw new Error(message() || "Could not save settings before updating.");
  }
}

function update(load: () => Promise<unknown>): Promise<boolean> {
  const next = pending.then(async (): Promise<boolean> => {
    try {
      const loaded = await load() as Profile;
      profile.set(loaded);
      const themeError = applyTheme();
      message.set(loaded.warning || themeError || loaded.bindings[0] || loaded.headphones?.warning ||
        (loaded.headphones?.pending ? "Speakers muted. Restore in Settings → General." : ""));
      return true;
    } catch (error) {
      message.set(String(error));
      return false;
    }
  });
  pending = next;
  return next;
}

export const refresh = (reason: string): Promise<boolean> => update(async () => {
  const state = await (reason === "start" ? Bip.start() : Bip.refresh(reason));
  if (["start", "config", "extensions"].includes(reason)) {
    guests.set(((await Extensions.list()) as GuestExtension[]).filter(g => g.enabled));
  }
  return state;
});
export const save = (
  group: string,
  key: string,
  value: string | number | boolean | string[] | string[][] | null,
): Promise<boolean> => {
  const write = update(() => Bip.edit(group, key, value));
  saving = write;
  void write.then(() => { if (saving === write) saving = undefined; });
  return write;
};
