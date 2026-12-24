import { host, signal, type HostValue } from "nsh";

export { Canvas, List, mount, signal, Text, View } from "nsh";
export { Button, Input } from "nsh/base";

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
  /** Persistent JSON, not secrets. Up to 64 keys of 64 KiB each per extension. */
  storage: {
    /** A missing key returns undefined, distinct from a stored null. */
    async get<T = HostValue>(key: string): Promise<T | undefined> {
      return (await host.call<{ value: T } | null>("bip.storage.get", { key }))?.value;
    },
    set: (key: string, value: HostValue) => host.call<void>("bip.storage.set", { key, value }),
    remove: (key: string) => host.call<void>("bip.storage.remove", { key }),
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
