import { Canvas, Text, View, host, signal, token, type HostValue } from "nsh";

export {
  Canvas,
  Image,
  List,
  Scroll,
  Text,
  View,
  cleanup,
  computed,
  effect,
  mount,
  signal,
  token,
  type HostValue,
} from "nsh";
export { Button, Input, Slider, Switch } from "nsh/base";

/** Surface metadata injected synchronously by the host before loading the extension module. */
export type SurfaceInfo = {
  kind: "view" | "launcher" | "island";
  size: "compact" | "half" | "full";
};

function readSurface(): SurfaceInfo {
  const raw = (globalThis as Record<string, unknown>).__bipSurface;
  if (raw && typeof raw === "object") {
    const obj = raw as Record<string, unknown>;
    const kind =
      obj.kind === "launcher" || obj.kind === "island" || obj.kind === "view"
        ? obj.kind
        : "view";
    const size =
      obj.size === "compact" || obj.size === "half" || obj.size === "full"
        ? obj.size
        : "full";
    return Object.freeze({ kind, size });
  }
  return Object.freeze({ kind: "view", size: "full" });
}

const surface: SurfaceInfo = readSurface();

function asRecord(value: unknown): Record<string, HostValue> {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, HostValue>)
    : {};
}

// This module is a chunk in the extension's VM. The host owns the namespace:
// callers never send an extension id, path, or another engine's channel.
const values = signal<Record<string, HostValue>>({});
const settingsValues = signal<Record<string, HostValue>>({});
host.on<Record<string, HostValue>>("bip.state", next => values.set(asRecord(next)));
host.on<Record<string, HostValue>>("bip.settings", next => settingsValues.set(asRecord(next)));
host.post("bip.subscribe");

/** A shared JSON-serializable value (up to 64 KiB), retained for this extension until Bip quits. */
function state<T extends HostValue = HostValue>(key: string, initial: T) {
  const read = (): T => {
    const current = values();
    return Object.prototype.hasOwnProperty.call(current, key) ? (current[key] as T) : initial;
  };
  return Object.assign(read, {
    set: (value: T) => host.call<void>("bip.set", { key, value }),
  });
}

async function getSetting<T extends HostValue = HostValue>(key: string): Promise<T | undefined>;
async function getSetting<T extends HostValue = HostValue>(key: string, fallback: T): Promise<T>;
async function getSetting<T extends HostValue = HostValue>(
  key: string,
  fallback?: T,
): Promise<T | undefined> {
  const res = await host.call<{ value: T } | null>("bip.settings.get", { key });
  return res && typeof res === "object" && Object.prototype.hasOwnProperty.call(res, "value")
    ? res.value
    : fallback;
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

/** Optional subtle audio cue for Dynamic Island activity transitions. */
export type IslandSound = "done" | "attention";

/** An extension-local activity. Progress is a fraction; `when` is a bundle id. */
export type Activity = {
  id: string;
  title: string;
  progress?: number;
  when?: string;
  sound?: IslandSound;
};

/** Contextual ⌘K card action registered by a launcher widget. */
export type CardAction = {
  id: string;
  label: string;
  shortcut?: string;
};

/** Return inserts `value` into the palette. No guest result runs a command. */
export type SearchHit = { id: string; title: string; value: string };

/** Options for `bip.exec`. Requires `[access].exec` in `extension.toml`. */
export type ExecOptions = {
  /** UTF-8 bytes written to the process's stdin before closing it (max 1 MiB). */
  stdin?: string;
  /** Keep stdin open until a completed stdout line contains this substring, then stop cleanly. */
  untilStdout?: string;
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

export type RingTone =
  | "foreground"
  | "primary"
  | "muted"
  | "secondary"
  | "destructive"
  | "on-blackout";
export type RingTrackTone = "divider" | "muted" | "border" | "island-border" | "secondary";

export type RingProps = {
  percent: number;
  size?: number;
  strokeWidth?: number;
  tone?: RingTone;
  trackTone?: RingTrackTone;
  label?: string;
  accessibilityLabel?: string;
  testID?: string;
};

function resolveRingTone(tone: RingTone): string {
  switch (tone) {
    case "primary":
      return token("primary");
    case "muted":
      return token("muted-foreground");
    case "secondary":
      return token("secondary-foreground");
    case "destructive":
      return token("destructive");
    case "on-blackout":
      return token("on-blackout");
    default:
      return token("foreground");
  }
}

function resolveRingTrackTone(tone: RingTrackTone): string {
  switch (tone) {
    case "muted":
      return token("muted");
    case "border":
      return token("border");
    case "island-border":
      return token("island-border");
    case "secondary":
      return token("secondary");
    default:
      return token("divider");
  }
}

function ringLabelClass(tone: RingTone): string {
  switch (tone) {
    case "primary":
      return "text-primary";
    case "muted":
      return "text-muted-foreground";
    case "secondary":
      return "text-secondary-foreground";
    case "destructive":
      return "text-destructive";
    case "on-blackout":
      return "text-on-blackout";
    default:
      return "text-foreground";
  }
}

/** Remaining-quota ring matching Bip's V5 visual system. */
export function Ring(p: RingProps) {
  const dimension = () => Math.max(0, Number.isFinite(p.size) ? p.size! : 36);
  const stroke = () => (Number.isFinite(p.strokeWidth) && p.strokeWidth! > 0 ? p.strokeWidth! : 3);
  const clamped = () => Math.max(0, Math.min(100, Number.isFinite(p.percent) ? p.percent : 0));
  const tone = () => p.tone ?? "foreground";
  const trackTone = () => p.trackTone ?? "divider";

  return (
    <View
      testID={p.testID}
      accessibilityLabel={p.accessibilityLabel ?? p.label ?? `${Math.round(clamped())}% remaining`}
      class="items-center justify-center"
      style={{ width: dimension(), height: dimension() }}
    >
      <Canvas
        style={{ width: dimension(), height: dimension() }}
        draw={(cx, { width, height }) => {
          const minDim = Math.min(width, height);
          if (!Number.isFinite(minDim) || minDim <= 0) return;
          const sw = Math.min(Math.max(0.5, stroke()), minDim / 2);
          const radius = Math.max(0.25, (minDim - sw) / 2);
          const centerX = width / 2;
          const centerY = height / 2;
          const pct = clamped();

          cx.save();
          cx.lineWidth = sw;
          cx.lineCap = "round";

          cx.beginPath();
          cx.strokeStyle = resolveRingTrackTone(trackTone());
          cx.arc(centerX, centerY, radius, 0, Math.PI * 2);
          cx.stroke();

          if (pct > 0) {
            const start = -Math.PI / 2;
            const end = start + (pct / 100) * Math.PI * 2;
            cx.beginPath();
            cx.strokeStyle = resolveRingTone(tone());
            cx.arc(centerX, centerY, radius, start, end);
            cx.stroke();
          }
          cx.restore();
        }}
      />
      <If when={p.label}>
        {text => (
          <View class="absolute inset-0 items-center justify-center">
            <Text class={`text-[10px] font-medium tabular-nums ${ringLabelClass(tone())}`}>
              {text()}
            </Text>
          </View>
        )}
      </If>
    </View>
  );
}

/** Semantic class presets matching Bip's active V5 theme tokens. */
export const ui = {
  surface: "flex-1 bg-background",
  card: "rounded-[13px] bg-card border border-divider",
  popover: "rounded-[14px] bg-popover border border-border overflow-hidden",
  row: "flex-row items-center gap-2 px-2.5 py-1.5 rounded-[9px] border-b border-divider",
  button:
    "h-7 px-2.5 rounded-[8px] items-center justify-center border border-border bg-secondary hover:bg-accent focus-visible:bg-accent disabled:opacity-50",
  input:
    "h-7 px-2.5 rounded-[8px] border border-border bg-input text-[12px] text-foreground placeholder:text-muted-foreground",
  pill: "rounded-full px-2.5 py-1 bg-secondary border border-divider flex-row items-center gap-1.5",
  divider: "h-px bg-divider",
  title: "text-[13px] text-foreground",
  secondary: "text-[12px] text-secondary-foreground",
  muted: "text-[11px] text-muted-foreground",
  accent: "text-[12px] text-primary",
  error: "text-[12px] text-destructive",
  islandTile: "flex-1 min-w-0 p-3.5 gap-2.5 bg-island-tile",
  islandHeading: "text-[11px] font-medium text-on-blackout/45 line-clamp-1",
  islandTitle: "text-[13px] font-medium text-on-blackout line-clamp-1",
  islandMuted: "text-[11px] text-on-blackout/45 line-clamp-1",
  islandRow:
    "flex-row items-center gap-2 rounded-[9px] bg-on-blackout/5 hover:bg-on-blackout/10 px-2.5 py-1.5",
} as const;

function handle(run: (query: string) => unknown) {
  return host.on<{ seq: number; query: string }>("bip.invoke", async payload => {
    if (!payload || typeof payload !== "object" || typeof payload.seq !== "number") return;
    const { seq } = payload;
    const query = typeof payload.query === "string" ? payload.query : "";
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
  surface,
  state,
  /** Declared extension settings managed by Bip's Settings UI. */
  settings: {
    get: getSetting,
    list: () => host.call<Record<string, HostValue>>("bip.settings.list"),
    onChange: (cb: (settings: Record<string, HostValue>) => void) =>
      host.on<Record<string, HostValue>>("bip.settings", next => cb(asRecord(next))),
    values: () => settingsValues(),
  },
  /** Open an external http(s) URL in the user's default browser. */
  openUrl: (url: string) => host.call<void>("bip.open_url", { url }),
  search: (run: (query: string) => SearchHit[] | Promise<SearchHit[]>) => handle(run),
  action: (run: () => void | string | Promise<void | string>) => handle(run),
  onPress: (press: () => void) => host.on("bip.press", press),
  /** Run an executable declared in `[access].exec` using the user's login-shell environment. */
  exec: (program: string, args: string[] = [], options: ExecOptions = {}) =>
    host.call<ExecResult>("bip.exec", {
      program,
      args,
      ...(options.stdin !== undefined ? { stdin: options.stdin } : {}),
      ...(options.untilStdout !== undefined ? { until_stdout: options.untilStdout } : {}),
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
  /** Launcher notifications, contextual actions, and navigation scoped to this extension. */
  launcher: {
    toast: (message: string) => host.call<void>("bip.launcher.toast", { message }),
    hud: (title: string, detail?: string) =>
      host.call<void>("bip.launcher.hud", detail !== undefined ? { title, detail } : { title }),
    close: () => host.call<void>("bip.launcher.close"),
    pushView: (command: string) => host.call<void>("bip.launcher.push_view", { command }),
    setCardActions: (actions: CardAction[]) =>
      host.call<void>("bip.launcher.set_card_actions", {
        actions: actions.map(action => ({
          id: action.id,
          label: action.label,
          ...(action.shortcut !== undefined ? { shortcut: action.shortcut } : {}),
        })),
      }),
    onCardAction: (handler: (id: string) => void) =>
      host.on<{ id: string }>("bip.card_action", ev => {
        if (ev && typeof ev.id === "string") handler(ev.id);
      }),
  },
  /** Read-only summary of configured global hotkeys. */
  hotkeys: {
    list: () => host.call<HotkeyBinding[]>("bip.hotkeys.list"),
  },
  /** Per-app audio mixer state and controls. */
  audio: {
    snapshot: () => host.call<AudioSnapshot>("bip.audio.snapshot"),
    setAppVolume: (id: string, percent: number) =>
      host.call<AudioSnapshot>("bip.audio.set_app_volume", {
        id,
        percent: Number.isFinite(percent) ? Math.round(percent) : percent,
      }),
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
    /** Launch or activate an application by bundle id. */
    launch: (id: string) => host.call<void>("bip.apps.launch", { id }),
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
    push: (activity: Activity) =>
      host.call<void>("bip.island.push", {
        id: activity.id,
        title: activity.title,
        ...(activity.progress !== undefined ? { progress: activity.progress } : {}),
        ...(activity.when !== undefined ? { when: activity.when } : {}),
        ...(activity.sound !== undefined ? { sound: activity.sound } : {}),
      }),
    /** Remove immediately, or show a result title for five seconds. */
    end: (id: string, title?: string, sound?: IslandSound) =>
      host.call<void>("bip.island.end", {
        id,
        ...(title !== undefined ? { title } : {}),
        ...(sound !== undefined ? { sound } : {}),
      }),
  },
};
