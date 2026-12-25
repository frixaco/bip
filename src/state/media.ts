import { Storage, batch, effect, signal, type Resource } from "nsh";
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

type PollerOptions<T> = {
  /** Retain last-known data across unsubscribe (stale-while-revalidate). */
  retain?: boolean;
  /** Skip immediate re-probe on re-subscribe when cached data is fresher than this (ms). */
  freshMs?: number;
  /** Optional Storage key to hydrate instantly on startup and persist snapshots. */
  storageKey?: string;
  /** Optional validator for persisted Storage values. */
  parse?: (raw: unknown) => T | undefined;
};

/**
 * Ref-counted shared poller: Palette Widgets, Dynamic Island, and optional
 * background warmer share one interval and one native/subprocess probe.
 */
function sharedPoller<T>(period: number, load: () => Promise<T>, options: PollerOptions<T> = {}) {
  const data = signal<T | undefined>(undefined);
  const error = signal<unknown>(undefined);
  const loading = signal(false);
  const state = signal<"unresolved" | "pending" | "ready" | "errored">("unresolved");
  let active = 0, inFlight = false, generation = 0;
  let fetchedAt = 0;
  let hydrated = false;
  let timer: number | undefined;

  async function hydrate() {
    if (hydrated || !options.storageKey || !options.parse) return;
    hydrated = true;
    try {
      const raw = await Storage.getItem(options.storageKey);
      if (!raw || data() !== undefined) return;
      const parsed = JSON.parse(raw) as { value?: unknown; fetchedAt?: unknown };
      const value = options.parse(parsed?.value);
      if (value === undefined) return;
      if (typeof parsed.fetchedAt === "number" && Number.isFinite(parsed.fetchedAt)) {
        fetchedAt = parsed.fetchedAt;
      }
      batch(() => {
        if (data() === undefined) {
          data.set(value);
          state.set("ready");
        }
      });
    } catch {
      // Ignore corrupt or unavailable cache.
    }
  }

  async function persist(value: T, now: number) {
    if (!options.storageKey) return;
    try {
      await Storage.setItem(options.storageKey, JSON.stringify({ value, fetchedAt: now }));
    } catch {
      // Best-effort cache write.
    }
  }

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
      const now = Date.now();
      fetchedAt = now;
      batch(() => { data.set(value); error.set(undefined); state.set("ready"); });
      void persist(value, now);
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
    fetchedAt = 0;
    batch(() => { data.set(undefined); error.set(undefined); loading.set(false); state.set("unresolved"); });
    if (options.storageKey) {
      void Storage.removeItem(options.storageKey).catch(() => {});
    }
  }

  const read = Object.assign(() => data(), {
    state, loading, error,
    refetch: () => { if (active > 0) void run(); },
  }) as SharedFeed<T>;

  const subscribe = function subscribe(enabled: () => boolean = () => true): SharedFeed<T> {
    effect(() => {
      if (!enabled()) return;
      if (active++ === 0) {
        queueMicrotask(() => {
          void hydrate().then(() => {
            if (active === 0) return;
            const freshMs = options.freshMs ?? 0;
            if (freshMs > 0 && data() !== undefined && fetchedAt > 0 && Date.now() - fetchedAt < freshMs) {
              return;
            }
            void run();
          });
        });
        timer = setInterval(() => { void run(); }, period);
      } else if (options.freshMs && fetchedAt > 0 && Date.now() - fetchedAt >= options.freshMs) {
        queueMicrotask(() => { if (active > 0) void run(); });
      }
      return () => {
        if (--active > 0) return;
        active = 0;
        inFlight = false;
        generation++;
        clearInterval(timer);
        timer = undefined;
        if (!options.retain) {
          queueMicrotask(() => {
            if (active > 0) return;
            batch(() => { data.set(undefined); error.set(undefined); loading.set(false); state.set("unresolved"); });
          });
        }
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
