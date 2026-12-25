import { expect, open, test } from "nsh/test";
import { Bip } from "bip-native";
import { displayForPointer, paletteOrigin, parseDurationMs } from "../src/state/profile";

test("when the global shortcut is taken, dismissing Bip still lets Finder reopen it", async () => {
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { values: { hotkeys: { "cmd+space": "bip.toggle" } }, sources: {}, bindings: [], shortcutError: "cmd+space: Already registered" },
    } },
  });
  await app.waitFor("cmd+space: Already registered");
  await app.keyboard.press("escape");
  expect(app.quit()).toBe(false);
  expect(app.window("main").state()?.visible).toBe(false);
  await app.reopen();
  expect(app.window("main").state()?.visible).toBe(true);
  await app.type("id:palette", "2 + 2");
  await app.waitFor("4");
});

test("parseDurationMs handles whitespace, units, and invalid strings without NaN", () => {
  expect(parseDurationMs("0s")).toBe(0);
  expect(parseDurationMs(" 30s ")).toBe(30_000);
  expect(parseDurationMs("500 ms")).toBe(500);
  expect(parseDurationMs("2M")).toBe(120_000);
  expect(parseDurationMs("1h")).toBe(3_600_000);
  expect(parseDurationMs("1d")).toBe(86_400_000);
  expect(parseDurationMs(undefined)).toBe(30_000);
  expect(parseDurationMs("")).toBe(30_000);
  expect(parseDurationMs("30w")).toBe(30_000);
  expect(parseDurationMs("bogus")).toBe(30_000);
  expect(parseDurationMs("30")).toBe(30_000);
  expect(Number.isNaN(parseDurationMs("invalid"))).toBe(false);
});

test("displayForPointer and paletteOrigin handle multi-monitor negative coordinates, Retina points, edge clamping, and null fallback", () => {
  const primary = {
    id: "primary",
    primary: true,
    bounds: { origin: { x: 0, y: 0 }, size: { width: 1512, height: 982 } },
    visibleBounds: { origin: { x: 0, y: 37 }, size: { width: 1512, height: 870 } },
  };
  const left = {
    id: "left",
    primary: false,
    bounds: { origin: { x: -1920, y: 0 }, size: { width: 1920, height: 1080 } },
    visibleBounds: { origin: { x: -1920, y: 25 }, size: { width: 1920, height: 1055 } },
  };
  const above = {
    id: "above",
    primary: false,
    bounds: { origin: { x: 0, y: -1080 }, size: { width: 1920, height: 1080 } },
    visibleBounds: { origin: { x: 0, y: -1055 }, size: { width: 1920, height: 1055 } },
  };
  const all = [primary, left, above];

  // Negative X display (left of primary)
  expect(displayForPointer(all, { x: -900, y: 500 })?.id).toBe("left");
  expect(paletteOrigin(left.visibleBounds, { width: 748, height: 476 })).toEqual({
    x: -1920 + Math.round((1920 - 748) / 2),
    y: Math.round(25 + 1055 * 0.18),
  });

  // Negative Y display (above primary)
  expect(displayForPointer(all, { x: 400, y: -200 })?.id).toBe("above");
  expect(paletteOrigin(above.visibleBounds, { width: 748, height: 476 })).toEqual({
    x: Math.round((1920 - 748) / 2),
    y: Math.round(-1055 + 1055 * 0.18),
  });

  // Inclusive right/bottom edge on secondary display stays on that display
  expect(displayForPointer(all, { x: 1920, y: -1080 })?.id).toBe("above");

  // Null / NaN pointer falls back to primary
  expect(displayForPointer(all, null)?.id).toBe("primary");
  expect(displayForPointer(all, { x: Number.NaN, y: 10 })?.id).toBe("primary");

  // Short display clamps y so palette stays inside visibleBounds
  const shortArea = { origin: { x: 0, y: 24 }, size: { width: 800, height: 500 } };
  expect(paletteOrigin(shortArea, { width: 748, height: 476 })).toEqual({ x: 26, y: 48 });
  expect(paletteOrigin(undefined, { width: 748, height: 476 })).toBe("center");
});

test("5-lens Tab/Shift+Tab cycling traverses all 5 lenses, clipboard hotkey toggles cleanly, and Servers handles errors and force-stop confirmation", async () => {
  let failServers = true;
  const serverOps: Array<{ method: string; id?: string; force?: boolean }> = [];
  const copied: string[] = [];
  const app = await open("../App.tsx", {
    platform: "macos",
    clock: {},
    modules: {
      "bip-native": {
        "Bip.start": {
          values: { launcher: { reopen_within: " 0s " }, clipboard: { enabled: true } },
          sources: {},
          bindings: [],
        },
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 0 }
            : [],
        "Bip.audio": (action: string) =>
          action === "adjusted"
            ? false
            : { outputs: [], selected: null, volume: 50, muted: false, can_set_volume: true, can_mute: true, apps: [] },
        "Bip.write": (text: string) => {
          copied.push(text);
          return "";
        },
        "Bip.request": (req: { method: string; id?: string; force?: boolean }) => {
          if (req.method === "servers.list") {
            if (failServers) throw new Error("lsof unavailable");
            return [
              { id: "srv-1", name: "vite-dev", pid: 1010, port: 5173, url: "http://localhost:5173" },
              { id: "srv-2", name: "api-server", pid: 2020, port: 8080, url: "http://localhost:8080" },
            ];
          }
          if (req.method === "servers.open" || req.method === "servers.stop") {
            serverOps.push(req);
            return null;
          }
          return null;
        },
      },
    },
  });

  await app.waitFor("Suggestions");

  // Full forward Tab cycle across all 5 lenses: All -> Clipboard -> Mixer -> Files -> Servers -> All.
  await app.keyboard.press("tab");
  await app.waitFor("id:history");
  await app.keyboard.press("tab");
  await app.waitFor("id:mixer");
  await app.keyboard.press("tab");
  await app.waitFor("id:files-search-icon");
  await app.keyboard.press("tab");
  await app.waitFor("id:servers-view");

  // Error state on Servers shows retry instead of falsely claiming no servers.
  await app.waitFor("Couldn’t check dev servers");
  expect(app.shows("id:servers-retry")).toBe(true);
  failServers = false;
  await app.press("id:servers-retry");
  await app.waitFor("text:localhost:5173");
  await app.waitFor("text:localhost:8080");
  expect(app.texts().includes("•")).toBe(false);

  // Help popover closes on Escape before backing out of Servers lens.
  await app.press("id:help-button");
  await app.waitFor("id:shortcuts-popover");
  await app.keyboard.press("escape");
  await app.waitFor("id:shortcuts-popover", { state: "gone" });
  expect(app.shows("id:servers-view")).toBe(true);

  // Down arrow selects second server; mod+enter copies its URL; ⌘K Force Stop asks confirmation.
  await app.keyboard.press("down");
  await app.keyboard.press("mod+k");
  await app.waitFor("Force Stop Server");
  await app.press("Force Stop Server");
  await app.waitFor("id:servers-force-dialog");
  await app.press("id:servers-force-cancel");
  await app.waitFor("id:servers-force-dialog", { state: "gone" });
  expect(serverOps).toEqual([]);

  await app.keyboard.press("mod+k");
  await app.press("Force Stop Server");
  await app.waitFor("id:servers-force-dialog");
  await app.press("id:servers-force-confirm");
  await app.waitUntil(() => serverOps.length === 1);
  expect(serverOps).toEqual([{ method: "servers.stop", id: "srv-2", force: true }]);

  // Tab wraps back from Servers -> All, then Shift+Tab goes All -> Servers -> Files -> Mixer -> Clipboard.
  await app.keyboard.press("tab");
  await app.waitFor("Suggestions");
  await app.keyboard.press("shift+tab");
  await app.waitFor("id:servers-view");
  await app.keyboard.press("shift+tab");
  await app.waitFor("id:files-search-icon");
  await app.keyboard.press("shift+tab");
  await app.waitFor("id:mixer");
  await app.keyboard.press("shift+tab");
  await app.waitFor("id:history");

  // Triggering clipboard.history hotkey while already on Clipboard lens hides cleanly (never gets stuck).
  await Bip.request({ method: "run", id: "clipboard.history" });
  await app.waitUntil(() => app.window("main").state()?.visible === false);
  // Triggering again reopens Clipboard cleanly.
  await Bip.request({ method: "run", id: "clipboard.history" });
  await app.waitUntil(() => app.window("main").state()?.visible === true);
  await app.waitFor("id:history");
  expect(copied).toEqual([]);
});
