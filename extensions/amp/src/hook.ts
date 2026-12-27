import { bip, cleanup, computed, signal } from "@bip/api";
import {
  isStoredThreads,
  pollThreads,
  STALE_AFTER_MS,
  type AmpThread,
  type StoredThreads,
} from "./shared";

export function useAmpThreads() {
  const sharedSnap = bip.state<StoredThreads | null>("threads", null);
  const cachedSnap = signal<StoredThreads | null>(null);
  const loading = signal(false);
  const localError = signal<string | null>(null);

  const snapshot = computed<StoredThreads | null>(() => {
    const live = sharedSnap();
    const cached = cachedSnap();
    const hasLive = isStoredThreads(live);
    const hasCached = isStoredThreads(cached);
    if (hasLive && hasCached) {
      return live.updatedAt >= cached.updatedAt ? live : cached;
    }
    if (hasLive) return live;
    if (hasCached) return cached;
    return null;
  });

  const threads = computed<AmpThread[]>(() => snapshot()?.threads ?? []);
  const waitingCount = computed(() => threads().filter(t => t.phase === "awaiting_approval").length);
  const workingCount = computed(() => threads().filter(t => t.phase === "working").length);
  const activeCount = computed(() => waitingCount() + workingCount());
  const errorNote = computed(() => localError() ?? snapshot()?.error ?? null);

  let disposed = false;

  async function refresh(force = false): Promise<void> {
    if (disposed || loading()) return;
    const current = snapshot();
    if (!force && current && Date.now() - current.updatedAt < STALE_AFTER_MS) {
      return;
    }
    loading.set(true);
    localError.set(null);
    try {
      const next = await pollThreads(current?.threads);
      if (!disposed) {
        const latest = cachedSnap();
        if (!latest || next.updatedAt >= latest.updatedAt) {
          cachedSnap.set(next);
        }
      }
    } catch (error) {
      if (!disposed) localError.set(String(error));
    } finally {
      if (!disposed) loading.set(false);
    }
  }

  async function hydrate(): Promise<void> {
    const stored = await bip.storage.get<StoredThreads>("threads").catch(() => undefined);
    if (disposed) return;
    if (isStoredThreads(stored)) {
      const current = snapshot();
      if (!current || stored.updatedAt > current.updatedAt) {
        cachedSnap.set(stored);
      }
    }
    const freshest = snapshot();
    if (!freshest || Date.now() - freshest.updatedAt >= STALE_AFTER_MS) {
      void refresh(true);
    }
  }

  void hydrate().catch(() => undefined);

  cleanup(() => {
    disposed = true;
  });

  function openUrl(url: string) {
    void bip.openUrl(url).catch(error => {
      if (!disposed) localError.set(String(error));
    });
  }

  function pushView(command: string) {
    void bip.launcher.pushView(command).catch(() => undefined);
  }

  return {
    snapshot,
    threads,
    waitingCount,
    workingCount,
    activeCount,
    loading,
    errorNote,
    refresh,
    openUrl,
    pushView,
  };
}
