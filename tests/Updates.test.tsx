import { expect, test } from "nsh/test";
import {
  checkForUpdates,
  configureUpdaterForTest,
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

  await installReadyUpdate({ force: true, paletteVisible: false, activeScriptCount: 0 });
  expect(order).toEqual([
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
  expect(order).toEqual(["rpc:updates.restart", "installAndRestart"]);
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
    request: async () => {
      restarted = true;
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
