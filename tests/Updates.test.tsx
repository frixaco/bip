import { expect, test } from "nsh/test";
import {
  checkForUpdates,
  configureUpdaterForTest,
  consumeSelfUpdateEvent,
  installReadyUpdate,
  isLoopbackFeedUrl,
  readyUpdate,
  runningVersionLabel,
  updateStatus,
} from "../src/state/updates";

test("OTA package update takes priority and persists restart snapshot before restartToPackage", async () => {
  const order: string[] = [];
  const progressSeen: (number | null)[] = [];
  let appChecked = false;
  let appRestarted = false;
  let restartEchoConsumed = false;

  configureUpdaterForTest({
    checkForPackage: async () => ({
      version: "0.1.0",
      build: 12,
      notes: "Hotfix patch",
      size: 2048,
    }),
    downloadPackage: async (onProgress) => {
      onProgress?.({ received: 512, total: 2048 });
      progressSeen.push(updateStatus().progress);
      onProgress?.({ received: 2048, total: 2048 });
      progressSeen.push(updateStatus().progress);
    },
    checkForUpdate: async () => {
      appChecked = true;
      return null;
    },
    request: async (payload) => {
      if (payload.method === "updates.check") {
        order.push(`rpc:updates.check:recorded=${String(payload.recorded)}:ready=${String(payload.ready_version ?? "")}`);
        return { skipped: false };
      }
      // The kernel emits `updates` before returning the restart snapshot.
      restartEchoConsumed = consumeSelfUpdateEvent();
      order.push(`rpc:${String(payload.method)}:force=${String(payload.force)}:vis=${String(payload.palette_visible)}:scripts=${String(payload.active_script_count)}`);
      return { ready: true };
    },
    restartToPackage: async () => {
      order.push("restartToPackage");
    },
    installAndRestart: async () => {
      appRestarted = true;
    },
  });

  const result = await checkForUpdates();
  expect(appChecked).toBe(false);
  expect(progressSeen).toEqual([0.25, 1]);
  expect(result).toEqual({
    kind: "package",
    version: "0.1.0",
    build: 12,
    notes: "Hotfix patch",
    canInstall: true,
  });
  expect(readyUpdate()).toEqual(result);
  expect(updateStatus().phase).toBe("ready");
  expect(updateStatus().progress).toBe(1);
  expect(consumeSelfUpdateEvent()).toBe(true);

  await installReadyUpdate({ force: true, paletteVisible: false, activeScriptCount: 0 });
  expect(restartEchoConsumed).toBe(true);
  expect(consumeSelfUpdateEvent()).toBe(false);
  expect(order).toEqual([
    "rpc:updates.check:recorded=true:ready=0.1.0",
    "rpc:updates.restart:force=true:vis=false:scripts=0",
    "restartToPackage",
  ]);
  expect(appRestarted).toBe(false);

  configureUpdaterForTest(null);
});

test("falls back to whole-app delta update and calls updates.restart before installAndRestart", async () => {
  const order: string[] = [];
  const progressSeen: (number | null)[] = [];
  let pkgRestarted = false;

  configureUpdaterForTest({
    checkForPackage: async () => null,
    checkForUpdate: async () => ({
      version: "0.2.0",
      notes: "Native shell upgrade",
      url: "https://github.com/frixaco/bip/releases/tag/v0.2.0",
      canInstall: true,
      shell: false,
    }),
    downloadUpdate: async (onProgress) => {
      onProgress?.({ received: 50, total: 100 });
      progressSeen.push(updateStatus().progress);
    },
    request: async (payload) => {
      order.push(`rpc:${String(payload.method)}`);
      return { ready: true };
    },
    restartToPackage: async () => {
      pkgRestarted = true;
    },
    installAndRestart: async () => {
      order.push("installAndRestart");
    },
  });

  const result = await checkForUpdates();
  expect(progressSeen).toEqual([0.5]);
  expect(result).toEqual({
    kind: "app",
    version: "0.2.0",
    notes: "Native shell upgrade",
    canInstall: true,
    url: "https://github.com/frixaco/bip/releases/tag/v0.2.0",
  });
  expect(updateStatus().phase).toBe("ready");

  await installReadyUpdate();
  expect(order).toEqual(["rpc:updates.check", "rpc:updates.restart", "installAndRestart"]);
  expect(pkgRestarted).toBe(false);

  configureUpdaterForTest(null);
});

test("non-installable app update opens release URL without calling restart RPC", async () => {
  const opened: string[] = [];
  let downloaded = false;
  let restarted = false;

  configureUpdaterForTest({
    checkForPackage: async () => null,
    checkForUpdate: async () => ({
      version: "0.3.0",
      notes: "Manual download",
      url: "https://github.com/frixaco/bip/releases/tag/v0.3.0",
      canInstall: false,
      shell: false,
    }),
    downloadUpdate: async () => {
      downloaded = true;
    },
    request: async (payload) => {
      if (payload.method === "updates.restart") restarted = true;
      return {};
    },
    openUrl: async (url) => {
      opened.push(url);
      return { opened: true };
    },
  });

  const result = await checkForUpdates();
  expect(downloaded).toBe(false);
  expect(result?.canInstall).toBe(false);
  expect(updateStatus().phase).toBe("ready");

  await installReadyUpdate();
  expect(opened).toEqual(["https://github.com/frixaco/bip/releases/tag/v0.3.0"]);
  expect(restarted).toBe(false);

  configureUpdaterForTest(null);
});

test("quiet check skips when mode is off or checkDue is false, and stays idle when up to date", async () => {
  let statusCalls = 0;
  let pkgCalls = 0;
  let appCalls = 0;

  configureUpdaterForTest({
    request: async (payload) => {
      if (payload.method === "updates.status") statusCalls++;
      return { mode: "ask", checkDue: false };
    },
    checkForPackage: async () => {
      pkgCalls++;
      return null;
    },
    checkForUpdate: async () => {
      appCalls++;
      return null;
    },
  });

  // quiet + mode="off" skips immediately without even hitting updates.status.
  expect(await checkForUpdates({ quiet: true, mode: "off" })).toBe(null);
  expect(statusCalls).toBe(0);
  expect(pkgCalls).toBe(0);
  expect(appCalls).toBe(0);
  expect(updateStatus().phase).toBe("idle");

  // quiet + checkDue=false skips network checks.
  expect(await checkForUpdates({ quiet: true, mode: "ask" })).toBe(null);
  expect(statusCalls).toBe(1);
  expect(pkgCalls).toBe(0);
  expect(appCalls).toBe(0);
  expect(updateStatus().phase).toBe("idle");

  // quiet + force=true checks network and stays idle when up to date.
  expect(await checkForUpdates({ quiet: true, mode: "ask", force: true })).toBe(null);
  expect(pkgCalls).toBe(1);
  expect(appCalls).toBe(1);
  expect(updateStatus().phase).toBe("idle");

  // interactive check reports up-to-date.
  expect(await checkForUpdates({ quiet: false })).toBe(null);
  expect(updateStatus().phase).toBe("up-to-date");

  configureUpdaterForTest(null);
});

test("failed updates.restart RPC prevents restart and surfaces error while keeping ready update", async () => {
  let restarted = false;

  configureUpdaterForTest({
    checkForPackage: async () => ({ version: "0.1.0", build: 15, notes: null }),
    downloadPackage: async () => {},
    request: async () => {
      throw new Error("Cannot restart for update while Cleaning Mode is active");
    },
    restartToPackage: async () => {
      restarted = true;
    },
  });

  await checkForUpdates();
  await installReadyUpdate();

  expect(restarted).toBe(false);
  expect(updateStatus().phase).toBe("error");
  expect(updateStatus().message).toContain("Cleaning Mode");
  expect(readyUpdate()?.build).toBe(15);
  expect(consumeSelfUpdateEvent()).toBe(false);

  configureUpdaterForTest(null);
});

test("runningVersionLabel formats OTA patch build, packaged shell build, and dev fallback", () => {
  configureUpdaterForTest({
    runningPackage: () => ({ version: "0.1.0", build: 12 }),
    shellInfo: () => ({ version: "0.1.0", build: 1, nshVersion: "0.11.0", packages: true }),
  });
  expect(runningVersionLabel()).toBe("0.1.0 (patch build 12)");

  configureUpdaterForTest({
    runningPackage: () => null,
    shellInfo: () => ({ version: "0.1.0", build: 1, nshVersion: "0.11.0", packages: true }),
  });
  expect(runningVersionLabel()).toBe("0.1.0 (build 1)");

  configureUpdaterForTest({
    runningPackage: () => {
      throw new Error("unavailable");
    },
    shellInfo: () => ({ version: null, build: null, nshVersion: "0.11.0", packages: false }),
  });
  expect(runningVersionLabel()).toBe("0.1.0 (dev)");

  configureUpdaterForTest(null);
});

test("isLoopbackFeedUrl detects local loopback feeds and forwards custom url to NSH 0.11 updater", async () => {
  expect(isLoopbackFeedUrl("http://127.0.0.1:4199/latest.json")).toBe(true);
  expect(isLoopbackFeedUrl("http://localhost:4199/latest.json")).toBe(true);
  expect(isLoopbackFeedUrl("http://[::1]:4199/latest.json")).toBe(true);
  expect(isLoopbackFeedUrl("https://github.com/frixaco/bip/releases/latest/download/latest.json")).toBe(false);
  expect(isLoopbackFeedUrl("http://example.com/latest.json")).toBe(false);

  const seenUrls: Array<string | null | undefined> = [];
  configureUpdaterForTest({
    checkForPackage: async (opts) => {
      seenUrls.push(opts?.url);
      return null;
    },
    checkForUpdate: async (opts) => {
      seenUrls.push(opts?.url);
      return null;
    },
  });

  await checkForUpdates({ url: "http://127.0.0.1:4199/latest.json" });
  expect(seenUrls).toEqual([
    "http://127.0.0.1:4199/latest.json",
    "http://127.0.0.1:4199/latest.json",
  ]);

  configureUpdaterForTest(null);
});

test("checkForUpdates records last_checked_epoch, transitions kernel to ReadyToRestart, and enables quiet auto-install", async () => {
  const recordedPayloads: Record<string, unknown>[] = [];
  let kernelReadyVersion: string | null = null;
  let lastCheckedRecorded = false;
  let restartedQuietly = false;

  configureUpdaterForTest({
    checkForPackage: async () => null,
    checkForUpdate: async () => null,
    request: async (payload) => {
      recordedPayloads.push(payload);
      if (payload.method === "updates.status") {
        return { mode: "install", checkDue: !lastCheckedRecorded };
      }
      if (payload.method === "updates.check") {
        lastCheckedRecorded = true;
        if (typeof payload.ready_version === "string" && payload.ready_version) {
          kernelReadyVersion = payload.ready_version;
        }
        return { skipped: false };
      }
      if (payload.method === "updates.restart") {
        if (!payload.force && !kernelReadyVersion) {
          throw new Error("No verified update is ready to restart");
        }
        return { ready: true };
      }
      return {};
    },
    restartToPackage: async () => {
      restartedQuietly = true;
    },
  });

  // 1. Up-to-date check records last_checked_epoch so a follow-up quiet check sees checkDue=false.
  expect(await checkForUpdates({ quiet: true, mode: "install" })).toBe(null);
  expect(lastCheckedRecorded).toBe(true);
  expect(recordedPayloads).toContainEqual({
    method: "updates.check",
    force: false,
    recorded: true,
  });
  // Self-triggered update echo is consumed once; subsequent external events are not suppressed.
  expect(consumeSelfUpdateEvent()).toBe(true);
  expect(consumeSelfUpdateEvent()).toBe(false);

  // Follow-up quiet check skips network because kernel now reports checkDue=false.
  const countBefore = recordedPayloads.length;
  expect(await checkForUpdates({ quiet: true, mode: "install" })).toBe(null);
  expect(recordedPayloads.slice(countBefore)).toEqual([{ method: "updates.status" }]);

  // 2. Forced check that downloads a package marks kernel ReadyToRestart so force=false succeeds!
  configureUpdaterForTest({
    checkForPackage: async () => ({ version: "0.2.1", build: 7, notes: "Quiet patch" }),
    downloadPackage: async () => {},
    request: async (payload) => {
      recordedPayloads.push(payload);
      if (payload.method === "updates.check") {
        if (typeof payload.ready_version === "string" && payload.ready_version) {
          kernelReadyVersion = payload.ready_version;
        }
        return { skipped: false };
      }
      if (payload.method === "updates.restart") {
        if (!payload.force && !kernelReadyVersion) {
          throw new Error("No verified update is ready to restart");
        }
        return { ready: true };
      }
      return {};
    },
    restartToPackage: async () => {
      restartedQuietly = true;
    },
  });

  const ready = await checkForUpdates({ quiet: true, mode: "install", force: true });
  expect(ready?.version).toBe("0.2.1");
  expect(kernelReadyVersion).toBe("0.2.1");
  expect(recordedPayloads).toContainEqual({
    method: "updates.check",
    force: true,
    recorded: true,
    ready_version: "0.2.1",
    ready_notes: "Quiet patch",
  });

  await installReadyUpdate({ force: false, paletteVisible: false, activeScriptCount: 0 });
  expect(restartedQuietly).toBe(true);

  configureUpdaterForTest(null);
});
