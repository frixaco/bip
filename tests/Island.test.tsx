import { expect, open, test } from "nsh/test";
import { parseHud, resolveHud } from "../src/island";
import { activityStatus, layoutRows, remainingPercent } from "../src/island/Expanded";

const BASE_CONTEXT = {
  hidden: false,
  haptics: false,
  playerFront: false,
  limitWarning: 80,
  modules: ["ai_limits", "servers", "shelf"],
  showAwake: true,
  showAiLimits: true,
  showServers: true,
  showShelf: true,
  showMediaHud: true,
};

test("activity stays hidden until a sustained hover and hides again on exit", async () => {
  const app = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": ({ method }: { method: string }) => {
        if (method === "island.context") return { hidden: false, haptics: false, playerFront: false, limitWarning: 80 };
        if (method === "island.list") return [{ id: "build", title: "Compiling", progress: 0.42, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await app.waitFor("id:island-open");
  const clock = app.clock!;
  expect(app.texts()).not.toContain("Compiling");
  await app.hover("id:island-open");
  await clock.runFor(150);
  await app.hover("Keep Awake");
  await clock.runFor(300);
  expect(app.texts()).not.toContain("Compiling");
  await app.hover("id:island-open");
  await clock.runFor(260);
  expect(app.texts()).toContain("Compiling");
  await app.waitFor("id:island-content");
  await app.hover("Keep Awake");
  await clock.runFor(210);
  expect(app.texts()).not.toContain("Compiling");
});

test("expanded V5 island renders 620pt solid-black 2-row 3-tile layout with remaining AI rings, servers, and file shelf", async () => {
  const requests: unknown[] = [];
  const written: string[] = [];
  const nowSec = Math.floor(Date.now() / 1000);
  const app = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": {
        values: { island: { enabled: true }, launcher: { usage: true } },
        bindings: [], sources: {},
      },
      "Bip.request": (req: { method: string; id?: unknown }) => {
        requests.push(req);
        if (req.method === "island.context") return { ...BASE_CONTEXT, limitWarning: 60 };
        if (req.method === "island.list") {
          return [
            { id: "amp:thread-1", title: "Refactor bridge", progress: null, when: null, finished: false, agent: "working" },
          ];
        }
        if (req.method === "servers.list") {
          return [
            { id: "srv-1", name: "next-dev", pid: 1201, port: 3000, url: "http://localhost:3000" },
            { id: "srv-2", name: "bun-api", pid: 1202, port: 5392, url: "http://localhost:5392" },
          ];
        }
        if (req.method === "shelf.list") {
          return [
            { id: 1, name: "DESIGN.md", path: "/tmp/DESIGN.md", available: true },
            { id: 2, name: "hero.png", path: "/tmp/hero.png", available: true },
            { id: 3, name: "notes.txt", path: "/tmp/notes.txt", available: true },
          ];
        }
        return [];
      },
      "Bip.widget": (source: string) => {
        if (source === "codex") {
          return [
            { name: "5h", used: 64, reset: nowSec + 72 * 60 },
            { name: "7d", used: 41, reset: nowSec + 3 * 86400 },
          ];
        }
        if (source === "antigravity") {
          return [
            { name: "5h", used: 28, reset: nowSec + 220 * 60 },
            { name: "7d", used: 73, reset: nowSec + 4 * 86400 },
          ];
        }
        return null;
      },
      "Bip.write": (text: string) => {
        written.push(text);
        return "";
      },
      "Bip.search": [
        { id: "app:fav", label: "Finder", kind: "Application", group: "Favorites", actions: ["open"], target: "" },
      ],
      "Bip.audio": { apps: [] },
    } },
  });

  await app.waitFor("id:island-open");
  await app.press("id:island-open");
  await app.waitFor("id:island-content");
  await app.waitFor("id:island-tile-ai-limits");
  await app.waitFor("id:island-tile-servers");
  await app.waitFor("id:island-tile-shelf");

  // Solid pure-black 620pt shell
  const surface = app.layout("id:island-surface")!;
  expect(surface.width).toBe(620);
  expect(app.viewStyle("id:island-surface")?.backgroundColor).toBe("#000000ff");

  // 2-row 3-tile geometry: Row 1 has AI Limits & Servers side-by-side; Row 2 has full-width File Shelf below
  const aiBox = app.layout("id:island-tile-ai-limits")!;
  const srvBox = app.layout("id:island-tile-servers")!;
  const shelfBox = app.layout("id:island-tile-shelf")!;
  expect(aiBox.y).toBe(srvBox.y);
  expect(srvBox.x).toBeGreaterThan(aiBox.x);
  expect(Math.abs(aiBox.width - srvBox.width)).toBeLessThanOrEqual(2);
  expect(shelfBox.y).toBeGreaterThan(aiBox.y);
  expect(shelfBox.width).toBeGreaterThan(aiBox.width);

  // Remaining % rings (not used %)
  await app.waitFor("id:island-ring-codex");
  expect(app.accessibility("id:island-ring-codex")?.label).toBe("Codex 36% remaining");
  expect(app.accessibility("id:island-ring-antigravity")?.label).toBe("Antigravity 72% remaining");
  const texts = app.texts();
  expect(texts).toContain("AI Limits Remaining");
  expect(texts).toContain("36%");
  expect(texts).toContain("72%");
  expect(texts).toContain("59% weekly");
  expect(texts).toContain("27% weekly");
  expect(texts).not.toContain("64%");
  expect(texts).not.toContain("28%");

  // No Amp agent tile, no Now Playing tile, no Favorites bar, no redundant server status labels
  expect(texts).not.toContain("Refactor bridge");
  expect(texts).not.toContain("Running");
  expect(app.shows("id:island-favorites")).toBe(false);
  expect(app.shows("id:island-media-open")).toBe(false);

  // Servers tile interactions
  expect(texts).toContain("next-dev");
  expect(texts).toContain(":3000");
  expect(texts).toContain("bun-api");
  expect(texts).toContain(":5392");
  await app.press("id:open-srv-1");
  await app.press("id:stop-srv-2");
  expect(requests).toContainEqual({ method: "servers.open", id: "srv-1" });
  expect(requests).toContainEqual({ method: "servers.stop", id: "srv-2", force: false });

  // File Shelf chips + Drag All (3) handle + inline notice HUD + auto-dismiss
  expect(texts).toContain("DESIGN.md");
  expect(texts).toContain("hero.png");
  expect(texts).toContain("notes.txt");
  expect(texts).toContain("Drag All (3)");
  await app.press("id:island-shelf-drag-all");
  expect(written).toContain("/tmp/DESIGN.md\n/tmp/hero.png\n/tmp/notes.txt");
  await app.waitFor("id:island-hud");
  // Expanded HUD must sit below the top bar so a hardware camera notch never obscures it.
  const topBarBox = app.layout("id:island-top-bar")!;
  const expandedHudBox = app.layout("id:island-expanded-hud")!;
  expect(expandedHudBox.y).toBeGreaterThanOrEqual(topBarBox.y + topBarBox.height);
  expect(app.texts()).toContain("Copied");
  expect(app.texts()).toContain("3 files");
  await app.clock!.runFor(1500);
  expect(app.shows("id:island-hud")).toBe(false);

  await app.press("id:shelf-remove-2");
  expect(requests).toContainEqual({ method: "shelf.remove", id: 2 });
});

test("top bar shows Awake countdown without Lid label and respects showAwake toggle", async () => {
  const requests: unknown[] = [];
  const activePower = {
    active: true, paused: false, source: "Manual", remaining: 6120,
    label: "1h 42m", lid: true, lidReady: true, withheld: false, accessibility: true,
  };
  const app = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string; value?: string }) => {
        requests.push(req);
        if (req.method === "island.context") return { ...BASE_CONTEXT, showAwake: true };
        if (req.method === "power.status") return activePower;
        if (req.method === "power.stop") return { ...activePower, active: false, remaining: null, label: "Off" };
        if (req.method === "power.extend") return { ...activePower, remaining: 7920, label: "2h 12m" };
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });

  await app.waitFor("id:island-open");
  await app.press("id:island-open");
  await app.waitFor("id:island-keep-awake-toggle");
  const texts = app.texts();
  expect(texts).toContain("Awake · 1h 42m");
  expect(texts.some(t => t.includes("Lid"))).toBe(false);

  // Right-click menu offers Extend +30m and Stop Keep Awake
  await app.rightClick("id:island-keep-awake-toggle");
  const menuLabels = (app.menu() ?? []).map(m => m.label);
  expect(menuLabels).toContain("Extend +30m");
  expect(menuLabels).toContain("Stop Keep Awake");
  await app.chooseMenuItem("Extend +30m");
  expect(requests).toContainEqual({ method: "power.extend", value: "30m" });

  // Clicking toggles keep awake off
  await app.press("id:island-keep-awake-toggle");
  expect(requests).toContainEqual({ method: "power.stop" });
  expect(app.shows("id:island-keep-awake-toggle")).toBe(false);

  // Turning showAwake off hides the Awake indicator even while active
  const hiddenApp = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") return { ...BASE_CONTEXT, showAwake: false };
        if (req.method === "power.status") return activePower;
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.5, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await hiddenApp.waitFor("id:island-open");
  await hiddenApp.press("id:island-open");
  await hiddenApp.waitFor("id:island-content");
  expect(hiddenApp.shows("id:island-keep-awake-toggle")).toBe(false);
});

test("module ordering and visibility toggles control which tiles render and where", async () => {
  const reordered = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, modules: ["shelf", "servers", "ai_limits"] };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });

  await reordered.waitFor("id:island-open");
  await reordered.press("id:island-open");
  await reordered.waitFor("id:island-tile-shelf");
  const shelfBox = reordered.layout("id:island-tile-shelf")!;
  const srvBox = reordered.layout("id:island-tile-servers")!;
  const aiBox = reordered.layout("id:island-tile-ai-limits")!;
  expect(shelfBox.y).toBeLessThan(srvBox.y);
  expect(srvBox.y).toBe(aiBox.y);
  expect(srvBox.x).toBeLessThan(aiBox.x);

  const filtered = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, showAiLimits: true, showServers: false, showShelf: false };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await filtered.waitFor("id:island-open");
  await filtered.press("id:island-open");
  await filtered.waitFor("id:island-tile-ai-limits");
  expect(filtered.shows("id:island-tile-servers")).toBe(false);
  expect(filtered.shows("id:island-tile-shelf")).toBe(false);
  // Single row-1 tile must expand to full width (588pt inside 620pt shell with 16pt padding) and preserve 164pt height.
  const soloAiBox = filtered.layout("id:island-tile-ai-limits")!;
  expect(soloAiBox.height).toBe(164);
  expect(soloAiBox.width).toBeGreaterThanOrEqual(580);

  // Two-tile layout (servers + shelf): solo row-1 servers tile expands full width at 164pt height above shelf.
  const twoTiles = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, showAiLimits: false, showServers: true, showShelf: true };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await twoTiles.waitFor("id:island-open");
  await twoTiles.press("id:island-open");
  await twoTiles.waitFor("id:island-tile-servers");
  await twoTiles.waitFor("id:island-tile-shelf");
  const soloSrvBox = twoTiles.layout("id:island-tile-servers")!;
  const twoShelfBox = twoTiles.layout("id:island-tile-shelf")!;
  expect(soloSrvBox.height).toBe(164);
  expect(Math.abs(soloSrvBox.width - twoShelfBox.width)).toBeLessThanOrEqual(2);
  expect(twoShelfBox.y).toBeGreaterThan(soloSrvBox.y);

  // Zero-tile layout renders a compact settings fallback instead of an empty collapsed shell.
  const zeroTiles = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, showAiLimits: false, showServers: false, showShelf: false };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await zeroTiles.waitFor("id:island-open");
  await zeroTiles.press("id:island-open");
  await zeroTiles.waitFor("id:island-empty-modules");
  expect(zeroTiles.shows("id:island-tile-ai-limits")).toBe(false);
  expect(zeroTiles.shows("id:island-tile-servers")).toBe(false);
  expect(zeroTiles.shows("id:island-tile-shelf")).toBe(false);
});

test("HUD parser and showMediaHud gate handle volume, muted, brightness, and copy notices cleanly", () => {
  expect(parseHud("Volume", "68%")).toEqual({
    kind: "level", icon: "volume", percent: 68, value: "68%", label: "Volume 68%",
  });
  expect(parseHud("Volume", "Muted")).toEqual({
    kind: "level", icon: "volume-mute", percent: 0, value: "Muted", label: "Volume Muted",
  });
  expect(parseHud("Brightness", "80%")).toEqual({
    kind: "level", icon: "sun", percent: 80, value: "80%", label: "Brightness 80%",
  });
  expect(parseHud("Copied", "✓")).toEqual({
    kind: "notice", icon: "check", title: "Copied", detail: "", label: "Copied",
  });

  // showMediaHud=false suppresses volume and brightness HUD while allowing non-media notices
  expect(resolveHud({ title: "Volume", detail: "68%" }, false)).toBeUndefined();
  expect(resolveHud({ title: "Brightness", detail: "80%" }, false)).toBeUndefined();
  expect(resolveHud({ title: "Copied", detail: "✓" }, false)).toEqual({
    kind: "notice", icon: "check", title: "Copied", detail: "", label: "Copied",
  });
  expect(resolveHud({ title: "Volume", detail: "68%" }, true)?.kind).toBe("level");

  // Layout packing, remaining percentage clamping, and activity status helpers
  expect(layoutRows(["ai_limits", "servers", "shelf"], { ai_limits: true, servers: true, shelf: true }))
    .toEqual([["ai_limits", "servers"], ["shelf"]]);
  expect(layoutRows(["shelf", "servers", "ai_limits"], { ai_limits: true, servers: true, shelf: true }))
    .toEqual([["shelf"], ["servers", "ai_limits"]]);
  expect(layoutRows(["ai_limits", "servers", "shelf"], { ai_limits: false, servers: true, shelf: false }))
    .toEqual([["servers"]]);
  expect(layoutRows(["ai_limits", "ai_limits", "shelf", "shelf"], { ai_limits: true, servers: true, shelf: true }))
    .toEqual([["ai_limits"], ["shelf"]]);
  expect(remainingPercent({ name: "5h", used: 64, reset: null })).toBe(36);
  expect(remainingPercent({ name: "5h", used: 120, reset: null })).toBe(0);
  expect(remainingPercent({ name: "5h", used: -5, reset: null })).toBe(100);
  expect(activityStatus({ id: "1", title: "Build", progress: 0.42, when: null, finished: false })).toBe("42%");
  expect(activityStatus({ id: "2", title: "Build", progress: null, when: null, finished: true })).toBe("Done");
  expect(activityStatus({ id: "3", title: "Agent", progress: null, when: null, finished: false, agent: "waiting" })).toBe("Needs approval");
});

test("dropping files on the island shelves them and works with reduce motion", async () => {
  const requests: unknown[] = [];
  const app = await open("../App.tsx", {
    platform: "macos", clock: {}, reducedMotion: true,
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string; uris?: string[] }) => {
        requests.push(req);
        if (req.method === "island.context") return BASE_CONTEXT;
        if (req.method === "island.list") return [{ id: "b", title: "Ready", progress: null, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });

  await app.waitFor("id:island-surface");
  await app.dropFiles("id:island-surface", ["file:///tmp/DESIGN.md", "file:///tmp/hero.png"]);
  await app.waitFor("id:island-content");
  expect(requests).toContainEqual({
    method: "shelf.add",
    uris: ["file:///tmp/DESIGN.md", "file:///tmp/hero.png"],
  });
});

test("fullscreen context hides island and restores it when fullscreen exits, and non-media HUD works with showMediaHud=false", async () => {
  let hidden = true;
  const hiddenApp = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") return { ...BASE_CONTEXT, hidden };
        if (req.method === "island.list") return [{ id: "b", title: "Ready", progress: null, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await hiddenApp.clock!.runFor(100);
  expect(hiddenApp.shows("id:island-surface")).toBe(false);
  // Once full-screen exits, the 1s coverage poll mounts the island surface again.
  hidden = false;
  await hiddenApp.clock!.runFor(1100);
  await hiddenApp.waitFor("id:island-surface");

  const gatedApp = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") return { ...BASE_CONTEXT, showMediaHud: false };
        if (req.method === "shelf.list") {
          return [
            { id: 1, name: "DESIGN.md", path: "/tmp/DESIGN.md", available: true },
            { id: 2, name: "notes.txt", path: "/tmp/notes.txt", available: true },
          ];
        }
        if (req.method === "island.list") return [{ id: "b", title: "Ready", progress: null, when: null, finished: false }];
        return [];
      },
      "Bip.write": () => "",
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await gatedApp.waitFor("id:island-open");
  await gatedApp.press("id:island-open");
  await gatedApp.waitFor("id:island-shelf-drag-all");
  // Non-media copy notices still render below the top bar when showMediaHud is false.
  await gatedApp.press("id:island-shelf-drag-all");
  await gatedApp.waitFor("id:island-hud-icon-check");
  expect(gatedApp.texts()).toContain("Copied");
  await gatedApp.clock!.runFor(1500);
  expect(gatedApp.shows("id:island-hud")).toBe(false);
});
