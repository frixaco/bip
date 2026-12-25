import { signal } from "nsh";
import { Application } from "nsh/desktop";
import { Bip, Extensions, type ExtensionInfo, type ResultRow } from "bip-native";
import { applyTheme } from "./theme";

type Profile = {
  files: boolean;
  sites: Record<string, string>;
  currency: string;
  shortcutError?: string;
  hotkeyConflicts?: { action: string; chord: string; reason: string }[];
  needsAccessibility?: boolean;
  mediaKeyError?: string;
  switcherError?: string;
  screenAccess?: boolean;
  reduceTransparency?: boolean;
  warning?: string;
  headphones?: { enabled: boolean; pending: boolean; warning?: string };
  bindings: string[];
  sources: Record<string, string>;
  values: {
    launcher?: { reopen_within?: string; widgets?: string[][]; widgets_hidden?: boolean; usage?: boolean };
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
    island?: { enabled?: boolean; open_on?: string; agents?: boolean; media_keys?: boolean; haptics?: boolean; full_screen?: string; widgets?: string[] };
    sounds?: { agents?: boolean };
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
export const guests = signal<ExtensionInfo[]>([]);
export const fileRevision = signal(0);
export const message = signal("");
export const assignment = signal<ResultRow>();
export const section = signal("");
export const defaultWidgets = [["ai-usage/limits:8", "keep-awake:4"]];
export const widgets = () => profile()?.values.launcher?.widgets ?? defaultWidgets;

export function quit() {
  try {
    Bip.prepareQuit();
    Application.quit();
  } catch (e) { message.set(String(e)); }
}

// Order file saves with watcher events, including rapid successive changes to one setting.
let pending = Promise.resolve();
function update(load: () => Promise<unknown>) {
  pending = pending.then(async () => {
    try {
      const next = await load() as Profile;
      profile.set(next);
      const themeError = applyTheme();
      message.set(next.warning || themeError || next.bindings[0] || next.headphones?.warning ||
        (next.headphones?.pending ? "Speakers muted. Restore in Settings → General." : ""));
    } catch (error) { message.set(String(error)); }
  });
  return pending;
}

export const refresh = (reason: string) => update(async () => {
  const state = await (reason === "start" ? Bip.start() : Bip.refresh(reason));
  if (["start", "config", "extensions"].includes(reason)) guests.set((await Extensions.list()).filter(g => g.enabled));
  return state;
});
export const save = (group: string, key: string, value: string | number | boolean | string[] | string[][] | null) =>
  update(() => Bip.edit(group, key, value));
