import { describe, expect, test } from "nsh/test";
import { advance, find, findGone, openHarness } from "./harness/app";
import { AI_USAGE_EXT_FIXTURE, makeProfile, mockPowerOff } from "./harness/fixtures";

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

describe("Dynamic Island component", () => {
  test("activity stays hidden until a sustained hover and hides again on exit", async () => {
    const app = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Bip.request": (req: { method: string }) => {
          if (req.method === "island.context") return { hidden: false, haptics: false, playerFront: false };
          if (req.method === "island.list") {
            return [{ id: "build", title: "Compiling", progress: 0.42, when: null, finished: false }];
          }
          if (req.method === "power.status") return mockPowerOff();
          return [];
        },
      },
    });

    await find(app, "label:Open Dynamic Island");
    expect(app.texts()).not.toContain("Compiling");

    // Brief hover below threshold does not expand
    await app.hover("label:Open Dynamic Island");
    await advance(app, 150);
    await app.hover("Keep Awake");
    await advance(app, 300);
    expect(app.texts()).not.toContain("Compiling");

    // Sustained hover expands and shows activity
    await app.hover("label:Open Dynamic Island");
    await advance(app, 260);
    await find(app, "role:region[Dynamic Island expanded]");
    expect(app.texts()).toContain("Compiling");

    // Returning mid-collapse reverses immediately, without a second hover delay.
    app.clock!.pause();
    await app.hover("Keep Awake");
    await advance(app, 300);
    expect(app.layout("label:Dynamic Island, drop files here")?.width).toBeLessThan(620);
    await app.hover("label:Dynamic Island, drop files here");
    await advance(app, 50);
    expect(app.layout("label:Dynamic Island, drop files here")?.width).toBe(620);
    await advance(app, 400);
    expect(app.texts()).toContain("Compiling");
    app.clock!.resume();

    // Exiting hover collapses again
    await app.hover("Keep Awake");
    await advance(app, 210);
    expect(app.texts()).not.toContain("Compiling");
  });

  test("expanded island renders solid-black 2-row 3-tile layout, top-bar activity, servers, file shelf, and inline HUD", async () => {
    const calls: Array<{ method: string; id?: unknown; force?: boolean }> = [];
    const writes: string[] = [];
    const activity = "Refactor bridge and update onboarding for the next release";

    const app = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Extensions.list": () => [AI_USAGE_EXT_FIXTURE],
        "Bip.write": (text: string) => { writes.push(text); },
        "Bip.request": (req: { method: string; id?: unknown; force?: boolean }) => {
          if (req.method === "island.context") return BASE_CONTEXT;
          if (req.method === "island.list") {
            return [{ id: "amp:thread-1", title: activity, progress: null, when: null, finished: false, agent: "working" }];
          }
          if (req.method === "servers.list") {
            return [
              { id: "srv-1", name: "next-dev", pid: 100, port: 3000, url: "http://localhost:3000" },
              { id: "srv-2", name: "bun-api", pid: 200, port: 5392, url: "http://localhost:5392" },
            ];
          }
          if (req.method === "shelf.list") {
            return [
              { id: 1, name: "DESIGN.md", path: "/tmp/DESIGN.md", available: true },
              { id: 2, name: "hero.png", path: "/tmp/hero.png", available: true },
              { id: 3, name: "notes.txt", path: "/tmp/notes.txt", available: true },
            ];
          }
          if (req.method === "power.status") return mockPowerOff();
          calls.push(req);
          return null;
        },
      },
    });

    await find(app, "label:Open Dynamic Island");
    await app.press("label:Open Dynamic Island");
    await find(app, "role:region[Dynamic Island expanded]");

    const surface = app.layout("label:Dynamic Island, drop files here")!;
    expect(surface.width).toBeGreaterThan(400);
    expect(app.viewStyle("label:Dynamic Island, drop files here")?.backgroundColor).toBeTruthy();

    // 2-row 3-tile geometry
    const aiBox = app.layout("role:region[ai-usage/limits tile]")!;
    const srvBox = app.layout("role:region[Servers tile]")!;
    const shelfBox = app.layout("role:region[File shelf tile]")!;
    expect(aiBox.y).toBe(srvBox.y);
    expect(srvBox.x).toBeGreaterThanOrEqual(aiBox.x + aiBox.width);
    expect(Math.abs(aiBox.width - srvBox.width)).toBeLessThanOrEqual(2);
    expect(shelfBox.y).toBeGreaterThanOrEqual(aiBox.y + aiBox.height);
    expect(shelfBox.width).toBeGreaterThan(aiBox.width);
    expect(shelfBox.x).toBe(aiBox.x);
    expect(shelfBox.x + shelfBox.width).toBeCloseTo(srvBox.x + srvBox.width, 0);

    // Long titles keep the full accessible name without pushing status into the camera area.
    expect(app.shows(`label:${activity}, Working`)).toBe(true);
    const status = app.layout("Working")!;
    expect(status.x + status.width).toBeLessThanOrEqual(surface.x + surface.width / 2);
    expect(app.texts()).not.toContain("Running");

    // Servers interactions
    expect(app.texts()).toContain("next-dev");
    expect(app.texts()).toContain(":3000");
    expect(app.texts()).toContain("bun-api");
    expect(app.texts()).toContain(":5392");
    await app.press("next-dev");
    expect(calls).toContainEqual({ method: "servers.open", id: "srv-1" });
    await app.press("label:Stop bun-api (5392)");
    expect(calls).toContainEqual({ method: "servers.stop", id: "srv-2", force: false });

    // File shelf + Drag All + inline notice HUD below top bar
    expect(app.texts()).toContain("DESIGN.md");
    expect(app.texts()).toContain("hero.png");
    expect(app.texts()).toContain("notes.txt");
    await app.press("Drag All (3)");
    expect(writes).toEqual(["/tmp/DESIGN.md\n/tmp/hero.png\n/tmp/notes.txt"]);

    await find(app, "label:Copied 3 paths");
    const topBarBox = app.layout("role:region[Dynamic Island top bar]")!;
    const hudBox = app.layout("label:Copied 3 paths")!;
    expect(hudBox.y).toBeGreaterThanOrEqual(topBarBox.y + topBarBox.height);
    expect(app.texts()).toContain("Copied");
    expect(app.texts()).toContain("3 paths");

    await advance(app, 1500);
    expect(app.shows("label:Copied 3 paths")).toBe(false);

    await app.press("label:Remove hero.png from shelf");
    expect(calls).toContainEqual({ method: "shelf.remove", id: 2 });
  });

  test("a mixed shelf counts only draggable files and copies the available file", async () => {
    const copies: unknown[] = [];
    const app = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Bip.request": (req: { method: string; id?: unknown }) => {
          if (req.method === "island.context") return BASE_CONTEXT;
          if (req.method === "island.list") return [{ id: "build", title: "Build", progress: 0.2, when: null, finished: false }];
          if (req.method === "power.status") return mockPowerOff();
          if (req.method === "shelf.list") return [
            { id: 1, name: "gone.txt", path: "/tmp/gone.txt", available: false },
            { id: 2, name: "here.txt", path: "/tmp/here.txt", available: true },
          ];
          if (req.method === "shelf.copy") copies.push(req.id);
          return [];
        },
      },
    });
    await find(app, "label:Open Dynamic Island");
    await app.press("label:Open Dynamic Island");
    await find(app, "here.txt");
    expect(app.shows("label:Drag (1)")).toBe(true);
    await app.press("label:Drag (1)");
    expect(copies).toEqual([2]);
    await find(app, "label:Copied 1 file");
  });

  test("top bar shows Awake countdown without Lid label, supports right-click extend and click stop, and respects showAwake", async () => {
    const powerCalls: Array<{ method: string; value?: string }> = [];
    let powerState = {
      active: true,
      paused: false,
      source: "Manual",
      remaining: 6120 as number | null,
      label: "1h 42m",
      lid: true,
      lidReady: true,
      withheld: false,
      accessibility: true,
    };

    const app = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Bip.request": (req: { method: string; value?: string }) => {
          if (req.method === "island.context") return BASE_CONTEXT;
          if (req.method === "island.list") {
            return [{ id: "build", title: "Build", progress: null, when: null, finished: false }];
          }
          if (req.method === "power.status") return powerState;
          if (req.method === "power.extend") {
            powerCalls.push(req);
            powerState = { ...powerState, remaining: 7920, label: "2h 12m" };
            return powerState;
          }
          if (req.method === "power.stop") {
            powerCalls.push(req);
            powerState = { ...powerState, active: false, remaining: null, label: "Off" };
            return powerState;
          }
          return [];
        },
      },
    });

    await find(app, "label:Open Dynamic Island");
    await app.press("label:Open Dynamic Island");
    await find(app, "label:Awake 1h 42m");
    expect(app.texts()).toContain("Awake · 1h 42m");
    expect(app.texts().some(t => t.includes("Lid"))).toBe(false);

    await app.rightClick("label:Awake 1h 42m");
    const menuLabels = (app.menu() ?? []).map(m => m.label);
    expect(menuLabels).toContain("Extend +30m");
    expect(menuLabels).toContain("Stop Keep Awake");
    await app.chooseMenuItem("Extend +30m");
    expect(powerCalls).toContainEqual({ method: "power.extend", value: "30m" });
    await find(app, "label:Awake 2h 12m");

    await app.press("label:Awake 2h 12m");
    expect(powerCalls).toContainEqual({ method: "power.stop" });
    await findGone(app, "label:Awake 2h 12m");

    // showAwake: false hides pill even when Keep Awake is active
    const hiddenPillApp = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Bip.request": (req: { method: string }) => {
          if (req.method === "island.context") return { ...BASE_CONTEXT, showAwake: false };
          if (req.method === "island.list") {
            return [{ id: "build", title: "Build", progress: null, when: null, finished: false }];
          }
          if (req.method === "power.status") return { ...powerState, active: true, label: "1h 42m" };
          return [];
        },
      },
    });
    await find(hiddenPillApp, "label:Open Dynamic Island");
    await hiddenPillApp.press("label:Open Dynamic Island");
    await find(hiddenPillApp, "role:region[Dynamic Island expanded]");
    expect(hiddenPillApp.shows("label:Awake 1h 42m")).toBe(false);
  });

  test("module ordering and visibility toggles control tile geometry across 3, 2, 1, and 0 tiles", async () => {
    const activeItem = [{ id: "build", title: "Build", progress: null, when: null, finished: false }];
    // 1. Reordered: shelf, servers, ai-usage/limits
    const reordered = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Extensions.list": () => [AI_USAGE_EXT_FIXTURE],
        "Bip.request": (req: { method: string }) =>
          req.method === "island.context"
            ? { ...BASE_CONTEXT, modules: ["shelf", "servers", "ai-usage/limits"] }
            : req.method === "island.list" ? activeItem
            : req.method === "power.status" ? mockPowerOff() : [],
      },
    });
    await find(reordered, "label:Open Dynamic Island");
    await reordered.press("label:Open Dynamic Island");
    await find(reordered, "role:region[File shelf tile]");
    const shelfBox = reordered.layout("role:region[File shelf tile]")!;
    const srvBox = reordered.layout("role:region[Servers tile]")!;
    const aiBox = reordered.layout("role:region[ai-usage/limits tile]")!;
    expect(shelfBox.y).toBeLessThan(srvBox.y);
    expect(srvBox.y).toBe(aiBox.y);
    expect(srvBox.x).toBeLessThan(aiBox.x);

    // 2. Solo tile expands full width
    const solo = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Extensions.list": () => [AI_USAGE_EXT_FIXTURE],
        "Bip.request": (req: { method: string }) =>
          req.method === "island.context"
            ? { ...BASE_CONTEXT, showServers: false, showShelf: false }
            : req.method === "island.list" ? activeItem
            : req.method === "power.status" ? mockPowerOff() : [],
      },
    });
    await find(solo, "label:Open Dynamic Island");
    await solo.press("label:Open Dynamic Island");
    await find(solo, "role:region[ai-usage/limits tile]");
    expect(solo.shows("role:region[Servers tile]")).toBe(false);
    expect(solo.shows("role:region[File shelf tile]")).toBe(false);
    const soloSurface = solo.layout("label:Dynamic Island, drop files here")!;
    const soloAi = solo.layout("role:region[ai-usage/limits tile]")!;
    expect(soloAi.height).toBeGreaterThan(100);
    expect(soloAi.width).toBeGreaterThan(soloSurface.width * 0.85);
    expect(soloAi.x + soloAi.width).toBeLessThanOrEqual(soloSurface.x + soloSurface.width);

    // 3. Two built-in tiles without extension
    const twoTiles = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Extensions.list": () => [],
        "Bip.request": (req: { method: string }) =>
          req.method === "island.context" ? BASE_CONTEXT
          : req.method === "island.list" ? activeItem
          : req.method === "power.status" ? mockPowerOff() : [],
      },
    });
    await find(twoTiles, "label:Open Dynamic Island");
    await twoTiles.press("label:Open Dynamic Island");
    await find(twoTiles, "role:region[Servers tile]");
    expect(twoTiles.shows("role:region[ai-usage/limits tile]")).toBe(false);
    const twoSrv = twoTiles.layout("role:region[Servers tile]")!;
    const twoShelf = twoTiles.layout("role:region[File shelf tile]")!;
    expect(twoSrv.height).toBeGreaterThan(100);
    expect(Math.abs(twoSrv.width - twoShelf.width)).toBeLessThanOrEqual(2);
    expect(twoShelf.y).toBeGreaterThanOrEqual(twoSrv.y + twoSrv.height);

    // 4. Zero tiles shows empty prompt
    const zeroTiles = await openHarness("./harness/island-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Extensions.list": () => [],
        "Bip.request": (req: { method: string }) =>
          req.method === "island.context"
            ? { ...BASE_CONTEXT, showServers: false, showShelf: false }
            : req.method === "island.list" ? activeItem
            : req.method === "power.status" ? mockPowerOff() : [],
      },
    });
    await find(zeroTiles, "label:Open Dynamic Island");
    await zeroTiles.press("label:Open Dynamic Island");
    await find(zeroTiles, "No tiles enabled · Open Settings");
    expect(zeroTiles.shows("role:region[Servers tile]")).toBe(false);
    expect(zeroTiles.shows("role:region[File shelf tile]")).toBe(false);
  });

  test("dropping files on the island shelves them with reduce motion, fullscreen hides/restores, and non-media HUD works with showMediaHud=false", async () => {
    const shelfAdds: string[][] = [];
    let hidden = true;

    const app = await openHarness("./harness/island-host.tsx", {
      reducedMotion: true,
      bipNative: {
        "Bip.start": makeProfile({ values: { island: { enabled: true } } }),
        "Bip.write": () => {},
        "Bip.request": (req: { method: string; uris?: string[] }) => {
          if (req.method === "island.context") return { ...BASE_CONTEXT, hidden, showMediaHud: false };
          if (req.method === "island.list") {
            return [{ id: "build", title: "Build", progress: null, when: null, finished: false }];
          }
          if (req.method === "shelf.add") {
            shelfAdds.push(req.uris ?? []);
            return null;
          }
          if (req.method === "shelf.list") {
            return [{ id: 1, name: "DESIGN.md", path: "/tmp/DESIGN.md", available: true }];
          }
          if (req.method === "power.status") return mockPowerOff();
          return [];
        },
      },
    });

    // Fullscreen hides island initially
    await advance(app, 100);
    expect(app.shows("label:Dynamic Island, drop files here")).toBe(false);

    // Exiting fullscreen restores island on poll
    hidden = false;
    await advance(app, 1100);
    await find(app, "label:Dynamic Island, drop files here");

    // Dropping files opens island and shelves URIs
    await app.dropFiles("label:Dynamic Island, drop files here", [
      "file:///tmp/DESIGN.md",
      "file:///tmp/hero.png",
    ]);
    await find(app, "role:region[Dynamic Island expanded]");
    expect(shelfAdds).toEqual([["file:///tmp/DESIGN.md", "file:///tmp/hero.png"]]);

    // Non-media HUD ("Copied") still shows when showMediaHud=false and auto-dismisses
    await app.press("Drag All (1)");
    await find(app, "label:Notice checkmark");
    expect(app.texts()).toContain("Copied");
    await advance(app, 1500);
    expect(app.shows("label:Notice checkmark")).toBe(false);
  });
});
