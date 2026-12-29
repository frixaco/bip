import { appInfo, computed, openUrl, signal, type Accessor } from "nsh";
import { Application } from "nsh/desktop";
import {
  checkForPackage,
  checkForUpdate,
  downloadPackage,
  downloadUpdate,
  installAndRestart,
  restartToPackage,
  runningPackage,
  shellInfo,
  type UpdateProgress,
} from "nsh/updater";
import { Bip } from "bip-native";
import { flushProfileChanges, profile } from "./profile";

export type ReadyUpdate = {
  kind: "package" | "app";
  version: string;
  build?: number;
  notes?: string | null;
  canInstall: boolean;
  url?: string;
};

export type UpdateStatusView = {
  phase: "idle" | "checking" | "downloading" | "ready" | "up-to-date" | "error";
  progress: number | null;
  message: string;
  ready: ReadyUpdate | null;
};

type UpdateRuntime = {
  checkForPackage: typeof checkForPackage;
  downloadPackage: typeof downloadPackage;
  restartToPackage: typeof restartToPackage;
  runningPackage: typeof runningPackage;
  shellInfo: typeof shellInfo;
  checkForUpdate: typeof checkForUpdate;
  downloadUpdate: typeof downloadUpdate;
  installAndRestart: typeof installAndRestart;
  openUrl: (url: string) => Promise<unknown>;
  request: (payload: Record<string, unknown>) => Promise<unknown>;
};

const defaultRuntime: UpdateRuntime = {
  checkForPackage: (opts) => checkForPackage(opts),
  downloadPackage: (onProgress) => downloadPackage(onProgress),
  restartToPackage: () => restartToPackage(),
  runningPackage: () => runningPackage(),
  shellInfo: () => shellInfo(),
  checkForUpdate: (opts) => checkForUpdate(opts),
  downloadUpdate: (onProgress, opts) => downloadUpdate(onProgress, opts),
  installAndRestart: () => installAndRestart(),
  openUrl: (url) => openUrl(url),
  request: (payload) => Bip.request(payload),
};

let runtime: UpdateRuntime = defaultRuntime;

const INITIAL_STATUS: UpdateStatusView = {
  phase: "idle",
  progress: null,
  message: "",
  ready: null,
};

const statusSignal = signal<UpdateStatusView>(INITIAL_STATUS);
let inFlight: Promise<ReadyUpdate | null> | null = null;
let selfUpdateEchoes = 0;
let selfUpdateClearTimer: ReturnType<typeof setTimeout> | undefined;

export const updateStatus: Accessor<UpdateStatusView> = () => statusSignal();
export const readyUpdate: Accessor<ReadyUpdate | null> = computed(() => statusSignal().ready);

// Both recording a check and preparing a restart emit `updates` before the
// request returns. A second check would compete with NSH's install operation.
async function requestWithUpdateEcho(payload: Record<string, unknown>): Promise<void> {
  selfUpdateEchoes++;
  if (selfUpdateClearTimer) clearTimeout(selfUpdateClearTimer);
  selfUpdateClearTimer = setTimeout(() => {
    selfUpdateEchoes = 0;
    selfUpdateClearTimer = undefined;
  }, 1000);
  try {
    await runtime.request(payload);
  } catch (err) {
    consumeSelfUpdateEvent();
    throw err;
  }
}

/**
 * Returns true if the incoming `updates` kernel event was emitted in response
 * to the UI's own check or restart request.
 */
export function consumeSelfUpdateEvent(): boolean {
  if (selfUpdateEchoes > 0) {
    selfUpdateEchoes--;
    if (selfUpdateEchoes === 0 && selfUpdateClearTimer) {
      clearTimeout(selfUpdateClearTimer);
      selfUpdateClearTimer = undefined;
    }
    return true;
  }
  return false;
}

async function recordKernelUpdateCheck(force: boolean, ready: ReadyUpdate | null): Promise<void> {
  const payload: Record<string, unknown> = {
    method: "updates.check",
    force,
    recorded: true,
  };
  if (ready?.canInstall) {
    payload.ready_version = ready.version;
    payload.ready_notes = ready.notes ?? null;
  }
  await requestWithUpdateEcho(payload).catch(() => {});
}

/** @internal Swap native updater/bridge bindings and reset reactive state in tests. */
export function configureUpdaterForTest(overrides?: Partial<UpdateRuntime> | null): void {
  runtime = overrides ? { ...defaultRuntime, ...overrides } : defaultRuntime;
  inFlight = null;
  selfUpdateEchoes = 0;
  if (selfUpdateClearTimer) {
    clearTimeout(selfUpdateClearTimer);
    selfUpdateClearTimer = undefined;
  }
  statusSignal.set(INITIAL_STATUS);
}

function progressFraction(progress: UpdateProgress): number | null {
  if (progress.total == null || !Number.isFinite(progress.total) || progress.total <= 0) {
    return null;
  }
  const ratio = progress.received / progress.total;
  if (!Number.isFinite(ratio)) return null;
  return Math.max(0, Math.min(1, ratio));
}

function errorMessage(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === "string" && err) return err;
  return fallback;
}

export function runningVersionLabel(): string {
  try {
    const pkg = runtime.runningPackage();
    if (pkg && typeof pkg === "object" && typeof pkg.version === "string" && pkg.version) {
      return `${pkg.version} (patch build ${pkg.build})`;
    }
  } catch {
    // Unavailable in headless or development runs.
  }
  try {
    const shell = runtime.shellInfo();
    if (shell && typeof shell === "object" && typeof shell.version === "string" && shell.version) {
      return shell.build != null ? `${shell.version} (build ${shell.build})` : shell.version;
    }
  } catch {
    // Unavailable in headless or development runs.
  }
  let fallbackVersion = "0.1.0";
  try {
    const info = appInfo();
    if (info && typeof info.version === "string" && info.version) {
      fallbackVersion = info.version;
    }
  } catch {
    // Keep default fallback version.
  }
  return `${fallbackVersion} (dev)`;
}

export function isLoopbackFeedUrl(url?: string | null): boolean {
  const trimmed = url?.trim();
  if (!trimmed) return false;
  return /^http:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?(\/|$)/i.test(trimmed);
}

function configuredFeedUrl(override?: string | null): string | undefined {
  const raw = (override ?? profile()?.values.updates?.feed_url)?.trim();
  return raw ? raw : undefined;
}

export async function checkForUpdates(
  options?: { quiet?: boolean; mode?: string; force?: boolean; url?: string },
): Promise<ReadyUpdate | null> {
  const quiet = options?.quiet ?? false;
  const mode = options?.mode;
  const force = options?.force ?? false;
  const feedUrl = configuredFeedUrl(options?.url);
  const checkOpts = feedUrl ? { url: feedUrl } : undefined;

  if (quiet && mode === "off") {
    return null;
  }

  if (inFlight) {
    return inFlight;
  }

  const run = (async (): Promise<ReadyUpdate | null> => {
    if (quiet && !force) {
      try {
        const status = await runtime.request({ method: "updates.status" }) as {
          mode?: string;
          checkDue?: boolean;
        } | null;
        if (status?.mode === "off" || status?.checkDue === false) {
          return null;
        }
      } catch {
        return null;
      }
    }

    if (!quiet) {
      statusSignal.set({
        phase: "checking",
        progress: null,
        message: "Checking for updates…",
        ready: null,
      });
    }

    try {
      // Check OTA signed code package (.nshpkg) first.
      const pkg = await runtime.checkForPackage(checkOpts);
      if (pkg) {
        const label = `Bip ${pkg.version} (patch build ${pkg.build})`;
        statusSignal.set({
          phase: "downloading",
          progress: 0,
          message: `Downloading ${label}…`,
          ready: null,
        });
        await runtime.downloadPackage((p) => {
          statusSignal.set({
            phase: "downloading",
            progress: progressFraction(p),
            message: `Downloading ${label}…`,
            ready: null,
          });
        });
        const ready: ReadyUpdate = {
          kind: "package",
          version: pkg.version,
          build: pkg.build,
          notes: pkg.notes ?? null,
          canInstall: true,
        };
        await recordKernelUpdateCheck(force, ready);
        statusSignal.set({
          phase: "ready",
          progress: 1,
          message: `${label} is ready to restart.`,
          ready,
        });
        return ready;
      }

      // Fall back to zstd delta-patched whole-app update.
      const app = await runtime.checkForUpdate(checkOpts);
      if (app) {
        if (app.canInstall) {
          statusSignal.set({
            phase: "downloading",
            progress: 0,
            message: `Downloading Bip ${app.version}…`,
            ready: null,
          });
          await runtime.downloadUpdate((p) => {
            statusSignal.set({
              phase: "downloading",
              progress: progressFraction(p),
              message: `Downloading Bip ${app.version}…`,
              ready: null,
            });
          });
          const ready: ReadyUpdate = {
            kind: "app",
            version: app.version,
            notes: app.notes ?? null,
            canInstall: true,
            url: app.url,
          };
          await recordKernelUpdateCheck(force, ready);
          statusSignal.set({
            phase: "ready",
            progress: 1,
            message: `Bip ${app.version} is ready to install.`,
            ready,
          });
          return ready;
        }

        const ready: ReadyUpdate = {
          kind: "app",
          version: app.version,
          notes: app.notes ?? null,
          canInstall: false,
          url: app.url,
        };
        await recordKernelUpdateCheck(force, ready);
        statusSignal.set({
          phase: "ready",
          progress: null,
          message: `Bip ${app.version} is available to download.`,
          ready,
        });
        return ready;
      }

      await recordKernelUpdateCheck(force, null);
      if (!quiet) {
        statusSignal.set({
          phase: "up-to-date",
          progress: null,
          message: "Bip is up to date.",
          ready: null,
        });
      }
      return null;
    } catch (err) {
      if (!quiet) {
        statusSignal.set({
          phase: "error",
          progress: null,
          message: errorMessage(err, "Update check failed."),
          ready: null,
        });
      }
      return null;
    }
  })();

  inFlight = run;
  try {
    return await run;
  } finally {
    if (inFlight === run) {
      inFlight = null;
    }
  }
}

export async function installReadyUpdate(
  options?: { force?: boolean; paletteVisible?: boolean; activeScriptCount?: number },
): Promise<void> {
  const ready = readyUpdate();
  if (!ready) {
    return;
  }
  if (!ready.canInstall) {
    if (ready.url) {
      await runtime.openUrl(ready.url);
    }
    return;
  }
  try {
    await flushProfileChanges();
    await requestWithUpdateEcho({
      method: "updates.restart",
      force: options?.force ?? true,
      palette_visible: options?.paletteVisible ?? false,
      active_script_count: options?.activeScriptCount ?? 0,
    });
    // NSH restarts skip quitRequest. Close the guard on actual quit, never
    // during staging: an install error must leave the live session running.
    const off = Application.on("quit", () => Bip.prepareQuit());
    try {
      if (ready.kind === "package") {
        await runtime.restartToPackage();
      } else {
        await runtime.installAndRestart();
      }
    } finally {
      off();
    }
  } catch (err) {
    statusSignal.set({
      phase: "error",
      progress: null,
      message: errorMessage(err, "Could not restart to install update."),
      ready,
    });
  }
}
