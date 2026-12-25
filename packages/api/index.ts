import { host, signal, type HostValue } from "nsh";

export { Canvas, Image, List, Scroll, Text, View, cleanup, computed, effect, mount, signal, token } from "nsh";
export { Button, Input, Slider, Switch } from "nsh/base";

// This module is a chunk in the extension's VM. The host owns the namespace:
// callers never send an extension id, path, or another engine's channel.
const values = signal<Record<string, HostValue>>({});
host.on<Record<string, HostValue>>("bip.state", next => values.set(next));
host.post("bip.subscribe");

/** A shared scalar, retained for this extension until Bip quits. */
function state<T extends number | boolean | string>(key: string, initial: T) {
  const read = () => {
    const value = values()[key];
    return typeof value === typeof initial ? value as T : initial;
  };
  return Object.assign(read, {
    set: (value: T) => host.call<void>("bip.set", { key, value }),
  });
}

/** A regular application, identified by its bundle id. */
export type App = { id: string; name: string; running: boolean };

/** A switcher window. Use its window id, not the app's pid, to focus it. */
export type Window = {
  id: number;
  pid: number;
  title: string;
  minimized: boolean;
  hidden: boolean;
  app: string;
  bundle: string;
};

/** An extension-local activity. Progress is a fraction; `when` is a bundle id. */
export type Activity = { id: string; title: string; progress?: number; when?: string };

/** Return inserts `value` into the palette. No guest result runs a command. */
export type SearchHit = { id: string; title: string; value: string };

/** Options for `bip.exec`. Requires `[access].exec` in `extension.toml`. */
export type ExecOptions = {
  /** UTF-8 bytes written to the process's stdin before closing it (max 1 MiB). */
  stdin?: string;
  /** Maximum runtime in milliseconds (100–60000, default 15000). */
  timeoutMs?: number;
};

/** Result returned by `bip.exec`. */
export type ExecResult = {
  status: number;
  stdout: string;
  stderr: string;
};

/** One entry returned by `bip.fs.list()`. */
export type FsEntry = {
  name: string;
  kind: "file" | "dir";
  size: number;
};

/** Read-only summary of one configured global hotkey binding. */
export type HotkeyBinding = {
  keys: string;
  command: string;
};

/** Audio output device reported by `bip.audio.snapshot()`. */
export type AudioOutput = {
  id: number;
  name: string;
  bluetooth: boolean;
};

/** Per-app mixer row reported by `bip.audio.snapshot()`. */
export type AudioApp = {
  id: string;
  name: string;
  bundle: string;
  playing: boolean;
  volume: number;
  muted: boolean;
  tapped: boolean;
  can_mix: boolean;
  excluded: boolean;
  optInAvailable?: boolean;
  warning: string | null;
};

/** Mixer snapshot returned by `bip.audio` methods. */
export type AudioSnapshot = {
  outputs: AudioOutput[];
  selected: number | null;
  volume: number;
  can_set_volume: boolean;
  muted: boolean;
  can_mute: boolean;
  warning: string | null;
  apps: AudioApp[];
};

/** Semantic class presets matching Bip's active V5 theme tokens. */
export const ui = {
  surface: "flex-1 bg-background",
  card: "rounded-[13px] bg-card border border-divider",
  popover: "rounded-[14px] bg-popover border border-border overflow-hidden",
  row: "flex-row items-center gap-2 px-2.5 py-1.5 rounded-[9px] border-b border-divider",
  button: "h-7 px-2.5 rounded-[8px] items-center justify-center border border-border bg-secondary hover:bg-accent focus-visible:bg-accent disabled:opacity-50",
  input: "h-7 px-2.5 rounded-[8px] border border-border bg-input text-[12px] text-foreground placeholder:text-muted-foreground",
  pill: "rounded-full px-2.5 py-1 bg-secondary border border-divider flex-row items-center gap-1.5",
  divider: "h-px bg-divider",
  title: "text-[13px] text-foreground",
  secondary: "text-[12px] text-secondary-foreground",
  muted: "text-[11px] text-muted-foreground",
  accent: "text-[12px] text-primary",
  error: "text-[12px] text-destructive",
} as const;

function handle(run: (query: string) => unknown) {
  return host.on<{ seq: number; query: string }>("bip.invoke", async ({ seq, query }) => {
    try {
      const result = await run(query);
      host.post("bip.answer", { seq, result: result ?? null });
    } catch (error) {
      host.post("bip.answer", { seq, error: String(error) });
    }
  });
}

/** Keys and activity ids use 1–64 lowercase ASCII letters, digits, `-` or `_`. */
export const bip = {
  state,
  search: (run: (query: string) => SearchHit[] | Promise<SearchHit[]>) => handle(run),
  action: (run: () => void | string | Promise<void | string>) => handle(run),
  onPress: (press: () => void) => host.on("bip.press", press),
  /** Run an executable declared in `[access].exec` using the user's login-shell environment. */
  exec: (program: string, args: string[] = [], options: ExecOptions = {}) =>
    host.call<ExecResult>("bip.exec", {
      program,
      args,
      ...(options.stdin !== undefined ? { stdin: options.stdin } : {}),
      ...(options.timeoutMs !== undefined ? { timeout_ms: options.timeoutMs } : {}),
    }),
  /** Sandboxed to this extension's private data directory (`<data>/extensions/<name>/files/`). */
  fs: {
    readText: (path: string) => host.call<string>("bip.fs.read_text", { path }),
    writeText: (path: string, text: string) => host.call<void>("bip.fs.write_text", { path, text }),
    remove: (path: string) => host.call<void>("bip.fs.remove", { path }),
    list: (path?: string) =>
      host.call<FsEntry[]>("bip.fs.list", path !== undefined ? { path } : {}),
  },
  /** Requires `[access].clipboard = true` in `extension.toml`. */
  clipboard: {
    readText: () => host.call<string | null>("bip.clipboard.read_text"),
    writeText: (text: string) => host.call<void>("bip.clipboard.write_text", { text }),
  },
  /** Launcher notifications and navigation scoped to this extension. */
  launcher: {
    toast: (message: string) => host.call<void>("bip.launcher.toast", { message }),
    hud: (title: string, detail?: string) =>
      host.call<void>("bip.launcher.hud", detail !== undefined ? { title, detail } : { title }),
    close: () => host.call<void>("bip.launcher.close"),
    pushView: (command: string) => host.call<void>("bip.launcher.push_view", { command }),
  },
  /** Read-only summary of configured global hotkeys. */
  hotkeys: {
    list: () => host.call<HotkeyBinding[]>("bip.hotkeys.list"),
  },
  /** Per-app audio mixer state and controls. */
  audio: {
    snapshot: () => host.call<AudioSnapshot>("bip.audio.snapshot"),
    setAppVolume: (id: string, percent: number) =>
      host.call<AudioSnapshot>("bip.audio.set_app_volume", { id, percent }),
    setAppMuted: (id: string, muted: boolean) =>
      host.call<AudioSnapshot>("bip.audio.set_app_muted", { id, muted }),
  },
  /** Persistent JSON, not secrets. Up to 64 keys of 64 KiB each per extension. */
  storage: {
    /** A missing key returns undefined, distinct from a stored null. */
    async get<T = HostValue>(key: string): Promise<T | undefined> {
      return (await host.call<{ value: T } | null>("bip.storage.get", { key }))?.value;
    },
    set: (key: string, value: HostValue) => host.call<void>("bip.storage.set", { key, value }),
    remove: (key: string) => host.call<void>("bip.storage.remove", { key }),
  },
  /** Per-extension OS keychain secrets. Requires `[access].secrets = true` in `extension.toml`. */
  secrets: {
    async get(key: string): Promise<string | undefined> {
      return (await host.call<{ value: string } | null>("bip.secrets.get", { key }))?.value;
    },
    set: (key: string, value: string) => host.call<void>("bip.secrets.set", { key, value }),
    remove: (key: string) => host.call<void>("bip.secrets.remove", { key }),
  },
  apps: {
    /** Installed and running apps, once per bundle id. */
    list: () => host.call<App[]>("bip.apps.list"),
    /** The current frontmost bundle id, or null if unavailable. */
    frontmost: () => host.call<string | null>("bip.apps.frontmost"),
  },
  /** Both calls require Bip to have Accessibility access to the entire Mac. */
  windows: {
    list: () => host.call<Window[]>("bip.windows.list"),
    /** Focus a window returned by list(). It may have closed since then. */
    focus: (id: number) => host.call<void>("bip.windows.focus", { id }),
  },
  power: {
    /** One idle-sleep hold per extension, released on disable or quit. */
    hold: () => host.call<void>("bip.power.hold"),
    /** Never stops a manual session or another extension's hold. */
    release: () => host.call<void>("bip.power.release"),
  },
  island: {
    /** Push the same id again to update its title and progress. */
    push: (activity: Activity) => host.call<void>("bip.island.push", activity),
    /** Remove immediately, or show a result title for five seconds. */
    end: (id: string, title?: string) => host.call<void>("bip.island.end", { id, title }),
  },
};
