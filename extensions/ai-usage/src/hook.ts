import { bip, cleanup, computed, signal } from "@bip/api";
import {
  DEFAULT_LOW_THRESHOLD,
  isStoredSnapshot,
  parseThreshold,
  refreshSnapshot,
  STALE_AFTER_MS,
  type StoredSnapshot,
} from "./shared";

export function useAiUsage() {
  const sharedSnap = bip.state<StoredSnapshot | null>("snapshot", null);
  const cachedSnap = signal<StoredSnapshot | null>(null);
  const loading = signal(false);
  const lowThreshold = signal(DEFAULT_LOW_THRESHOLD);
  const errorNote = signal<string | null>(null);

  const snapshot = computed<StoredSnapshot | null>(() => {
    const live = sharedSnap();
    const cached = cachedSnap();
    const hasLive = isStoredSnapshot(live);
    const hasCached = isStoredSnapshot(cached);
    if (hasLive && hasCached) {
      return live.updatedAt >= cached.updatedAt ? live : cached;
    }
    if (hasLive) return live;
    if (hasCached) return cached;
    return null;
  });

  let disposed = false;

  async function refresh(force = false): Promise<void> {
    if (disposed || loading()) return;
    const current = snapshot();
    if (!force && current && Date.now() - current.updatedAt < STALE_AFTER_MS) {
      return;
    }
    loading.set(true);
    errorNote.set(null);
    try {
      const next = await refreshSnapshot(current?.providers);
      if (!disposed) {
        const latest = cachedSnap();
        if (!latest || next.updatedAt >= latest.updatedAt) {
          cachedSnap.set(next);
        }
      }
    } catch (error) {
      if (!disposed) errorNote.set(String(error));
    } finally {
      if (!disposed) loading.set(false);
    }
  }

  async function hydrate(): Promise<void> {
    const [stored, warningSetting] = await Promise.all([
      bip.storage.get<StoredSnapshot>("snapshot").catch(() => undefined),
      bip.settings
        .get("limit_warning", String(DEFAULT_LOW_THRESHOLD))
        .catch(() => String(DEFAULT_LOW_THRESHOLD)),
    ]);
    if (disposed) return;
    lowThreshold.set(parseThreshold(warningSetting));
    if (isStoredSnapshot(stored)) {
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

  const stopSettings = bip.settings.onChange(settings => {
    if ("limit_warning" in settings) {
      lowThreshold.set(parseThreshold(settings.limit_warning));
    }
  });

  void hydrate().catch(() => undefined);

  cleanup(() => {
    disposed = true;
    stopSettings();
  });

  function openUrl(url: string) {
    void bip.openUrl(url).catch(error => {
      if (!disposed) errorNote.set(String(error));
    });
  }

  return {
    snapshot,
    loading,
    lowThreshold,
    errorNote,
    refresh,
    openUrl,
  };
}
