import { batch, effect, signal, type Resource } from "nsh";
import { Bip } from "bip-native";

export type Track = {
  title: string;
  artist: string;
  app: string;
  playing: boolean;
  artwork?: string;
};

export function poll<T>(value: Resource<T>, period: number, enabled: () => boolean = () => true) {
  effect(() => {
    if (!enabled()) return;
    const timer = setInterval(() => {
      if (enabled() && !value.loading()) value.refetch();
    }, period);
    return () => clearInterval(timer);
  });
}

export type SharedFeed<T> = {
  (): T | undefined;
  state: () => "unresolved" | "pending" | "ready" | "errored";
  loading: () => boolean;
  error: () => unknown;
  refetch: () => void;
};

/**
 * Ref-counted shared poller: Palette Widgets and Dynamic Island share one
 * interval and one native/subprocess probe.
 */
function sharedPoller<T>(period: number, load: () => Promise<T>) {
  const data = signal<T | undefined>(undefined);
  const error = signal<unknown>(undefined);
  const loading = signal(false);
  const state = signal<"unresolved" | "pending" | "ready" | "errored">("unresolved");
  let active = 0;
  let inFlight = false;
  let generation = 0;
  let timer: ReturnType<typeof setInterval> | undefined;

  async function run() {
    if (inFlight || active === 0) return;
    const gen = ++generation;
    inFlight = true;
    batch(() => {
      loading.set(true);
      if (state() === "unresolved") state.set("pending");
    });
    try {
      const value = await load();
      if (gen !== generation) return;
      batch(() => { data.set(value); error.set(undefined); state.set("ready"); });
    } catch (e) {
      if (gen !== generation) return;
      batch(() => { error.set(e); state.set("errored"); });
    } finally {
      if (gen === generation) { inFlight = false; loading.set(false); }
    }
  }

  function reset() {
    generation++;
    inFlight = false;
    if (active === 0 && timer !== undefined) {
      clearInterval(timer);
      timer = undefined;
    }
    batch(() => {
      data.set(undefined);
      error.set(undefined);
      loading.set(false);
      state.set("unresolved");
    });
  }

  const read = Object.assign(() => data(), {
    state,
    loading,
    error,
    refetch: () => { if (active > 0) void run(); },
  }) as SharedFeed<T>;

  const subscribe = function subscribe(enabled: () => boolean = () => true): SharedFeed<T> {
    effect(() => {
      if (!enabled()) return;
      if (active++ === 0) {
        queueMicrotask(() => {
          if (active > 0) void run();
        });
        timer = setInterval(() => { void run(); }, period);
      }
      return () => {
        if (--active > 0) return;
        active = 0;
        inFlight = false;
        generation++;
        if (timer !== undefined) {
          clearInterval(timer);
          timer = undefined;
        }
        queueMicrotask(() => {
          if (active > 0) return;
          batch(() => {
            data.set(undefined);
            error.set(undefined);
            loading.set(false);
            state.set("unresolved");
          });
        });
      };
    });
    return read;
  };

  return Object.assign(subscribe, { reset });
}

export async function nowPlaying(): Promise<Track | null> {
  try {
    return (await Bip.widget("media")) as Track;
  } catch (e) {
    // Keep the idle label stable while polling, just like an active track.
    if (String(e).includes("No current player")) return null;
    throw e;
  }
}

export const useMedia = sharedPoller<Track | null>(3000, nowPlaying);
