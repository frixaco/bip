import { expect, open, test } from "nsh/test";
import { parseHud, resolveHud } from "../src/island";
import { activityStatus, layoutRows } from "../src/island/Expanded";

const BASE_CONTEXT = {
  hidden: false,
  haptics: false,
  playerFront: false,
  modules: ["ai-usage/limits", "servers", "shelf"],
  showAwake: true,
  showServers: true,
  showShelf: true,
  showMediaHud: true,
};

const AI_USAGE_EXT = {
  name: "ai-usage",
  title: "AI Usage",
  bundled: true,
  installed: true,
  source: "bundled",
  canUpdate: false,
  enabled: true,
  approved: true,
  commands: [{ id: "ext:ai-usage/show", title: "AI Usage", action: false }],
  search: false,
  background: [180],
  launcher: ["ai-usage/limits"],
  island: ["ai-usage/limits"],
  widgets: [
    {
      id: "ai-usage/limits",
      title: "AI Limits",
      surfaces: ["launcher", "island"],
      launcherSpan: 8,
      islandSize: "half",
    },
  ],
  settings: [],
  permissions: [],
  error: null,
  running: true,
  activeViews: 1,
  lastUsedMs: null,
  calls: 1,
  heapLimitMb: 256,
  logs: [],
};

test("activity stays hidden until a sustained hover and hides again on exit", async () => {
  const app = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": ({ method }: { method: string }) => {
        if (method === "island.context") return { hidden: false, haptics: false, playerFront: false };
        if (method === "island.list") return [{ id: "build", title: "Compiling", progress: 0.42, when: null, finished: false }];
        return [];
      },
      "Bip.search": [], "Bip.audio": { apps: [] },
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

test("expanded island renders solid-black 2-row 3-tile layout with extension tile, servers, file shelf, and top-bar extension activity", async () => {
  const requests: unknown[] = [];
  const written: string[] = [];
  const app = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": {
        values: { island: { enabled: true } },
        bindings: [], sources: {},
      },
      "Extensions.list": () => [AI_USAGE_EXT],
      "Bip.request": (req: { method: string; id?: unknown }) => {
        requests.push(req);
        if (req.method === "island.context") return { ...BASE_CONTEXT };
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
  await app.waitFor("id:island-tile-ai-usage/limits");
  await app.waitFor("id:island-tile-servers");
  await app.waitFor("id:island-tile-shelf");

  // Expanded shell has positive width and distinct opaque blackout background
  const surface = app.layout("id:island-surface")!;
  expect(surface.width).toBeGreaterThan(400);
  expect(app.viewStyle("id:island-surface")?.backgroundColor).toBeTruthy();

  // 2-row 3-tile geometry: Row 1 has ai-usage/limits & Servers side-by-side without overlap; Row 2 has full-width File Shelf below
  const aiBox = app.layout("id:island-tile-ai-usage/limits")!;
  const srvBox = app.layout("id:island-tile-servers")!;
  const shelfBox = app.layout("id:island-tile-shelf")!;
  expect(aiBox.y).toBe(srvBox.y);
  expect(srvBox.x).toBeGreaterThanOrEqual(aiBox.x + aiBox.width);
  expect(Math.abs(aiBox.width - srvBox.width)).toBeLessThanOrEqual(2);
  expect(shelfBox.y).toBeGreaterThanOrEqual(aiBox.y + aiBox.height);
  expect(shelfBox.width).toBeGreaterThan(aiBox.width);
  expect(shelfBox.x).toBe(aiBox.x);
  expect(shelfBox.x + shelfBox.width).toBeCloseTo(srvBox.x + srvBox.width, 0);

  // Extension activity pushed to island.list (e.g. an Amp thread) renders cleanly in the top bar
  await app.waitFor("id:island-activity-amp:thread-1");
  const texts = app.texts();
  expect(texts).toContain("Refactor bridge");
  expect(texts).toContain("Working");

  // No Now Playing tile, no Favorites bar, no redundant server status labels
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
      "Bip.search": [], "Bip.audio": { apps: [] },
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
      "Bip.search": [], "Bip.audio": { apps: [] },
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
      "Extensions.list": () => [AI_USAGE_EXT],
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, modules: ["shelf", "servers", "ai-usage/limits"] };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });

  await reordered.waitFor("id:island-open");
  await reordered.press("id:island-open");
  await reordered.waitFor("id:island-tile-shelf");
  await reordered.waitFor("id:island-tile-ai-usage/limits");
  const shelfBox = reordered.layout("id:island-tile-shelf")!;
  const srvBox = reordered.layout("id:island-tile-servers")!;
  const aiBox = reordered.layout("id:island-tile-ai-usage/limits")!;
  expect(shelfBox.y).toBeLessThan(srvBox.y);
  expect(srvBox.y).toBe(aiBox.y);
  expect(srvBox.x).toBeLessThan(aiBox.x);

  const filtered = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Extensions.list": () => [AI_USAGE_EXT],
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, showServers: false, showShelf: false };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await filtered.waitFor("id:island-open");
  await filtered.press("id:island-open");
  await filtered.waitFor("id:island-tile-ai-usage/limits");
  expect(filtered.shows("id:island-tile-servers")).toBe(false);
  expect(filtered.shows("id:island-tile-shelf")).toBe(false);
  // Single row-1 tile expands to fill the surface width within horizontal padding.
  const filteredSurface = filtered.layout("id:island-surface")!;
  const soloAiBox = filtered.layout("id:island-tile-ai-usage/limits")!;
  expect(soloAiBox.height).toBeGreaterThan(100);
  expect(soloAiBox.width).toBeGreaterThan(filteredSurface.width * 0.85);
  expect(soloAiBox.x + soloAiBox.width).toBeLessThanOrEqual(filteredSurface.x + filteredSurface.width);

  // Two-tile layout (servers + shelf, no extension enabled): solo row-1 servers tile matches shelf width above shelf.
  const twoTiles = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Extensions.list": () => [],
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, showServers: true, showShelf: true };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await twoTiles.waitFor("id:island-open");
  await twoTiles.press("id:island-open");
  await twoTiles.waitFor("id:island-tile-servers");
  await twoTiles.waitFor("id:island-tile-shelf");
  expect(twoTiles.shows("id:island-tile-ai-usage/limits")).toBe(false);
  const soloSrvBox = twoTiles.layout("id:island-tile-servers")!;
  const twoShelfBox = twoTiles.layout("id:island-tile-shelf")!;
  expect(soloSrvBox.height).toBeGreaterThan(100);
  expect(Math.abs(soloSrvBox.width - twoShelfBox.width)).toBeLessThanOrEqual(2);
  expect(twoShelfBox.y).toBeGreaterThanOrEqual(soloSrvBox.y + soloSrvBox.height);

  // Zero-tile layout renders a compact settings fallback instead of an empty collapsed shell.
  const zeroTiles = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Extensions.list": () => [],
      "Bip.request": (req: { method: string }) => {
        if (req.method === "island.context") {
          return { ...BASE_CONTEXT, showServers: false, showShelf: false };
        }
        if (req.method === "island.list") return [{ id: "b", title: "Work", progress: 0.2, when: null, finished: false }];
        return [];
      },
      "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await zeroTiles.waitFor("id:island-open");
  await zeroTiles.press("id:island-open");
  await zeroTiles.waitFor("id:island-empty-modules");
  expect(zeroTiles.texts()).toContain("No tiles enabled · Open Settings");
  expect(zeroTiles.shows("id:island-tile-ai-usage/limits")).toBe(false);
  expect(zeroTiles.shows("id:island-tile-servers")).toBe(false);
  expect(zeroTiles.shows("id:island-tile-shelf")).toBe(false);
});

test("HUD parser, showMediaHud gate, layoutRows packing, and activityStatus helpers work cleanly", () => {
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

  // Layout packing for built-ins and extension tiles (half & full)
  const aiHalf = new Map<string, "half" | "full">([["ai-usage/limits", "half"]]);
  expect(layoutRows(["ai-usage/limits", "servers", "shelf"], { servers: true, shelf: true, extensions: aiHalf }))
    .toEqual([["ai-usage/limits", "servers"], ["shelf"]]);
  expect(layoutRows(["shelf", "servers", "ai-usage/limits"], { servers: true, shelf: true, extensions: aiHalf }))
    .toEqual([["shelf"], ["servers", "ai-usage/limits"]]);

  // Multiple half-width extension tiles + full-width extension tile
  const multiExt = new Map<string, "half" | "full">([
    ["ai-usage/limits", "half"],
    ["amp/threads", "half"],
    ["custom/banner", "full"],
  ]);
  expect(
    layoutRows(["ai-usage/limits", "amp/threads", "custom/banner", "servers"], {
      servers: true,
      shelf: true,
      extensions: multiExt,
    }),
  ).toEqual([["ai-usage/limits", "amp/threads"], ["custom/banner"], ["servers"]]);
  expect(
    layoutRows(["ai-usage/limits", "custom/banner", "amp/threads"], {
      servers: false,
      shelf: false,
      extensions: multiExt,
    }),
  ).toEqual([["ai-usage/limits"], ["custom/banner"], ["amp/threads"]]);

  // Hiding built-ins and skipping disabled extension tiles not present in extensions map
  expect(layoutRows(["ai-usage/limits", "servers", "shelf"], { servers: true, shelf: false, extensions: new Map() }))
    .toEqual([["servers"]]);
  expect(layoutRows(["ai-usage/limits", "amp/threads", "servers"], { servers: false, shelf: false, extensions: aiHalf }))
    .toEqual([["ai-usage/limits"]]);

  // Deduplication
  expect(layoutRows(["ai-usage/limits", "ai-usage/limits", "shelf", "shelf"], { servers: true, shelf: true, extensions: aiHalf }))
    .toEqual([["ai-usage/limits"], ["shelf"]]);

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
      "Bip.search": [], "Bip.audio": { apps: [] },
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
      "Bip.search": [], "Bip.audio": { apps: [] },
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
      "Bip.search": [], "Bip.audio": { apps: [] },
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
