import { cleanup, computed, resource, signal } from "nsh";
import { Extensions } from "bip-native";
import {
  message,
  profile,
  type ExtensionSettingMeta,
  type ExtensionVerifyResult,
  type GuestExtension,
} from "./profile";

export type ExtensionsHost = typeof Extensions & {
  verify?: (target: string) => Promise<ExtensionVerifyResult>;
  install?: (source: string) => Promise<unknown>;
  update?: (name: string) => Promise<unknown>;
  setSetting?: (name: string, key: string, value: unknown) => Promise<void>;
  setSecret?: (name: string, key: string, value: string | null) => Promise<void>;
};

export const extensionsHost = Extensions as unknown as ExtensionsHost;

export const RELOAD_FEEDBACK_MS = 1200;

export const extensionsInstallOpen = signal(false);
export const extensionsRefreshTick = signal(0);
export const extensionsHasUpdates = signal(false);

export function triggerExtensionsRefresh() {
  extensionsRefreshTick.update(n => n + 1);
}

export function extensionDiagnostic(error: unknown): string {
  return String(error).replace(/^(Error: )+/, "");
}

export function extensionSourceLabel(source?: string): string {
  const lower = (source ?? "").toLowerCase();
  if (lower === "bundled") return "Built-in";
  if (lower === "git") return "Git";
  if (lower === "local" || lower === "user") return "Local";
  return source || "Local";
}

export function clampBackgroundIntervalSeconds(seconds: number): number {
  return Math.max(1, Number.isFinite(seconds) ? seconds : 60);
}

export function useExtensionManager(options: {
  onSync?: () => unknown | Promise<unknown>;
  refreshTick?: () => number;
  prefixedErrors?: boolean;
}) {
  const catalog = resource(
    () => [profile(), options.refreshTick?.() ?? 0] as const,
    async () => {
      const list = (await Extensions.list()) as GuestExtension[];
      extensionsHasUpdates.set(list.some(item => item.installed !== false && item.canUpdate));
      return list;
    },
  );

  const pending = signal(false);
  const failure = signal("");
  const verifyResults = signal<Record<string, ExtensionVerifyResult>>({});
  const settingDrafts = signal<Record<string, string>>({});
  const reloading = signal<Record<string, boolean>>({});
  const installSource = signal("");
  const sourceVerify = signal<ExtensionVerifyResult>();
  const removing = signal<GuestExtension>();

  let disposed = false;
  const reloadTimers = new Map<string, ReturnType<typeof setTimeout>>();
  cleanup(() => {
    disposed = true;
    for (const timer of reloadTimers.values()) clearTimeout(timer);
    reloadTimers.clear();
  });

  const busy = () => pending() || catalog.loading();
  const formatError = (prefix: string, e: unknown) =>
    options.prefixedErrors ? `${prefix}: ${extensionDiagnostic(e)}` : extensionDiagnostic(e);

  const error = () =>
    failure()
    || (catalog.error()
      ? formatError("Couldn’t read extensions", catalog.error())
      : "");

  const installed = computed(() => (catalog() ?? []).filter(row => row.installed !== false));
  const available = computed(() => (catalog() ?? []).filter(row => row.installed === false));

  const draftKey = (extName: string, key: string) => `${extName}:${key}`;

  function draftFor(extName: string, setting: ExtensionSettingMeta): string {
    const key = draftKey(extName, setting.key);
    const drafts = settingDrafts();
    if (key in drafts) return drafts[key];
    if (setting.kind === "secret") return "";
    return String(setting.value ?? setting.defaultValue ?? "");
  }

  function setDraft(extName: string, key: string, value: string) {
    settingDrafts.update(prev => ({ ...prev, [draftKey(extName, key)]: value }));
  }

  function clearDraft(extName: string, key: string) {
    settingDrafts.update(prev => {
      const k = draftKey(extName, key);
      if (!(k in prev)) return prev;
      const next = { ...prev };
      delete next[k];
      return next;
    });
  }

  function dismissVerify(name: string) {
    verifyResults.update(prev => {
      if (!(name in prev)) return prev;
      const next = { ...prev };
      delete next[name];
      return next;
    });
  }

  async function syncCatalog(checkProfileMessage = false) {
    const previous = profile();
    await options.onSync?.();
    if (!disposed) {
      if (checkProfileMessage && previous === profile() && options.onSync && message()) {
        failure.set(formatError("Couldn’t refresh extensions", message()));
      }
      catalog.refetch();
    }
  }

  async function refreshAll(toggleRow?: GuestExtension, nextEnabled?: boolean) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (toggleRow) {
        Extensions.setEnabled(toggleRow.name, nextEnabled ?? !toggleRow.enabled);
      }
      await syncCatalog(true);
    } catch (e) {
      if (!disposed) failure.set(formatError("Couldn’t refresh extensions", e));
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function changeAccess(row: GuestExtension, allow: boolean) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (allow) await Extensions.approve(row.name);
      else await Extensions.revoke(row.name);
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(formatError("Couldn’t update permissions", e));
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function verifySource() {
    const source = installSource().trim();
    if (!source || busy()) return;
    pending.set(true);
    failure.set("");
    sourceVerify.set(undefined);
    try {
      if (typeof extensionsHost.verify !== "function") throw new Error("Verification unavailable");
      const result = await extensionsHost.verify(source);
      if (!disposed) sourceVerify.set(result);
    } catch (e) {
      if (!disposed) {
        sourceVerify.set({ ok: false, permissions: [], entries: 0, error: extensionDiagnostic(e) });
      }
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function installExtension(source: string, onClearPanel?: () => void) {
    const trimmed = source.trim();
    if (!trimmed || busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof extensionsHost.install !== "function") throw new Error("Install unavailable");
      await extensionsHost.install(trimmed);
      if (!disposed && onClearPanel) {
        installSource.set("");
        sourceVerify.set(undefined);
        onClearPanel();
      }
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(formatError("Couldn’t install extension", e));
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function verifyExtension(name: string) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof extensionsHost.verify !== "function") throw new Error("Verification unavailable");
      const result = await extensionsHost.verify(name);
      if (!disposed) verifyResults.update(prev => ({ ...prev, [name]: result }));
    } catch (e) {
      if (!disposed) {
        verifyResults.update(prev => ({
          ...prev,
          [name]: { ok: false, permissions: [], entries: 0, error: extensionDiagnostic(e) },
        }));
      }
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function updateExtension(name: string) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof extensionsHost.update !== "function") throw new Error("Update unavailable");
      await extensionsHost.update(name);
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(formatError("Couldn’t update extension", e));
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function saveSetting(name: string, key: string, value: unknown) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof extensionsHost.setSetting !== "function") throw new Error("Settings unavailable");
      await extensionsHost.setSetting(name, key, value);
      clearDraft(name, key);
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(formatError("Couldn’t save setting", e));
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function saveSecret(name: string, key: string, value: string | null) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof extensionsHost.setSecret !== "function") throw new Error("Secrets unavailable");
      await extensionsHost.setSecret(name, key, value);
      clearDraft(name, key);
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(formatError("Couldn’t update secret", e));
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  function reloadExtension(name: string) {
    Extensions.reload(name);
    reloading.update(prev => ({ ...prev, [name]: true }));
    const existing = reloadTimers.get(name);
    if (existing) clearTimeout(existing);
    const id = setTimeout(() => {
      reloadTimers.delete(name);
      if (!disposed) {
        reloading.update(prev => ({ ...prev, [name]: false }));
        catalog.refetch();
      }
    }, RELOAD_FEEDBACK_MS);
    reloadTimers.set(name, id);
  }

  async function confirmRemove(onRemoved?: (name: string) => void) {
    const target = removing();
    if (!target || busy()) return;
    pending.set(true);
    failure.set("");
    try {
      await Extensions.remove(target.name);
      removing.set(undefined);
      dismissVerify(target.name);
      onRemoved?.(target.name);
      await syncCatalog();
    } catch (e) {
      if (!disposed) {
        removing.set(undefined);
        failure.set(formatError("Couldn’t remove extension", e));
      }
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  return {
    catalog,
    installed,
    available,
    pending,
    failure,
    busy,
    error,
    verifyResults,
    dismissVerify,
    settingDrafts,
    draftFor,
    setDraft,
    clearDraft,
    reloading,
    reloadExtension,
    installSource,
    sourceVerify,
    removing,
    refreshAll,
    changeAccess,
    verifySource,
    installExtension,
    verifyExtension,
    updateExtension,
    saveSetting,
    saveSecret,
    confirmRemove,
  };
}
