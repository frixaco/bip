import { describe, expect, test } from "nsh/test";
import { SETTINGS_POSITION_KEY, parseSettingsPosition } from "../src/settings/Settings";
import { find, findGone, openApp } from "./harness/app";
import { SAFARI_ROW, makeProfile, mockPowerOff } from "./harness/fixtures";

const SEARCH_INPUT = "label:Search apps, files, or calculate…";

describe("Palette core flows", () => {
  test("opening always routes typing to the current search, even after a button took focus", async () => {
    const app = await openApp({ bipNative: { "Bip.search": [SAFARI_ROW] } });
    await find(app, "Suggestions");
    await app.press("role:tab[All]");
    await app.keyboard.press("s");
    expect(app.value(SEARCH_INPUT)).toBe("s");

    await app.press("label:Close palette");
    await app.reopen();
    await app.keyboard.press("a");
    await app.keyboard.press("f");
    expect(app.value(SEARCH_INPUT)).toBe("saf");

    await app.keyboard.press("mod+k");
    await app.press("label:Close palette");
    await app.reopen();
    await app.keyboard.press("b");
    expect(app.value("label:Search actions")).toBe("b");
    expect(app.value(SEARCH_INPUT)).toBe("saf");
  });

  test("Enter hides the palette before launching, restores failed searches and reopens clean after success", async () => {
    const attempts: string[] = [];
    const visibleAtLaunch: boolean[] = [];
    const app = await openApp({
      bipNative: {
        "Bip.search": [SAFARI_ROW],
        "Bip.perform": (_id: string, query: string) => {
          visibleAtLaunch.push(app.window("main").state()!.visible);
          attempts.push(query);
          if (attempts.length === 1) throw new Error("Launch failed");
          return null;
        },
      },
    });
    await find(app, "Suggestions");
    await app.type(SEARCH_INPUT, "safri");
    await app.keyboard.press("enter");
    await find(app, "label:Clear search");
    expect(app.window("main").state()?.visible).toBe(true);
    await app.keyboard.press("enter");
    expect(attempts).toEqual(["safri", "safri"]);
    expect(visibleAtLaunch).toEqual([false, false]);
    expect(app.window("main").state()?.visible).toBe(false);
    await app.reopen();
    await findGone(app, "label:Clear search");
    expect(app.shows("label:Palette lenses")).toBe(true);
    await app.keyboard.press("4");
    expect(app.value(SEARCH_INPUT)).toBe("4");
  });

  test("search, narrow and filter app actions with icons, destructive ordering, and keyboard focus restore", async () => {
    const app = await openApp({
      bipNative: { "Bip.search": [SAFARI_ROW] },
    });
    await find(app, "Suggestions");

    await app.type(SEARCH_INPUT, "safri");
    await find(app, "Safari");

    await app.keyboard.press("mod+k");
    await find(app, "Show in Finder");
    expect(app.shows("label:Show in Finder icon")).toBe(true);
    expect(app.shows("label:Copy Bundle ID icon")).toBe(true);
    expect(app.shows("label:Uninstall… icon")).toBe(true);
    for (const badge of ["⇧⌘I", "⌥⌘O", "⌃⌘C"]) {
      expect(app.texts()).not.toContain(badge);
    }

    const revealY = app.layout("label:Actions >> text:Show in Finder")!.y;
    const bundleY = app.layout("label:Actions >> text:Copy Bundle ID")!.y;
    const uninstallY = app.layout("label:Actions >> text:Uninstall…")!.y;
    expect(revealY).toBeLessThan(uninstallY);
    expect(bundleY).toBeLessThan(uninstallY);

    await app.type("label:Search actions", "bundle");
    await find(app, "Copy Bundle ID");
    expect(app.texts()).not.toContain("Show in Finder");

    // Escape with filter clears filter first
    await app.keyboard.press("escape");
    await find(app, "Show in Finder");

    // Non-matching filter offers Clear filter
    await app.type("label:Search actions", "zzqqzz");
    await find(app, "No actions");
    await app.press("label:Clear filter");
    await find(app, "Show in Finder");

    // Escape with empty filter closes panel
    await app.keyboard.press("escape");
    expect(app.texts()).not.toContain("Show in Finder");

    // Clear search returns to Suggestions, typing restores focus, Escape clears
    await app.press("label:Clear search");
    await find(app, "Suggestions");
    await app.keyboard.press("4");
    await find(app, "label:Clear search");
    await app.keyboard.press("escape");
    await find(app, "Suggestions");
  });

  test("floating notices keep their edge and respect Reduce Transparency", async () => {
    for (const reduceTransparency of [false, true]) {
      const app = await openApp({
        bipNative: { "Bip.start": makeProfile({ reduceTransparency, warning: "Invalid configuration" }), "Bip.search": [SAFARI_ROW] },
      });
      await find(app, "Invalid configuration");
      const notice = app.viewStyle("role:alert")!;
      expect(notice.boxShadow?.length).toBeGreaterThanOrEqual(2);
      if (reduceTransparency) expect(notice.backgroundColor).toMatch(/ff$/i);
      else expect(notice.backgroundColor).toBeFalsy();
    }
  });

  test("Settings opens over a search, preserves query on close, and persists settings window position", async () => {
    const app = await openApp({
      realKernel: true,
      storage: { [SETTINGS_POSITION_KEY]: JSON.stringify({ x: 120, y: 80 }) },
    });
    await find(app, "Suggestions");

    await app.type(SEARCH_INPUT, "keep awake settings");
    await find(app, "Keep Awake Settings");

    await app.keyboard.press("mod+,");
    await find(app, "Check for Updates…");
    expect(app.windowIds()).toContain("settings");
    expect(app.window("main").state()?.visible).toBe(true);
    expect(app.shows("label:Start at login")).toBe(true);

    await app.window("settings").pressClose();
    await findGone(app, "Check for Updates…");
    expect(app.windowIds()).not.toContain("settings");
    expect(app.texts()).toContain("Keep Awake Settings");
    expect(app.texts()).not.toContain("Suggestions");
    expect(parseSettingsPosition(app.storage()[SETTINGS_POSITION_KEY])).not.toBeNull();

    // Enter on specific settings rows jumps directly to their section
    await app.clear(SEARCH_INPUT);
    await app.type(SEARCH_INPUT, "file search settings");
    await find(app, "File Search Settings");
    await app.keyboard.press("enter");
    await find(app, "Search folders");
    await app.window("settings").pressClose();

    await app.clear(SEARCH_INPUT);
    await app.type(SEARCH_INPUT, "clipboard settings");
    await find(app, "Clipboard Settings");
    await app.keyboard.press("enter");
    await find(app, "Keep unpinned items");
    await app.window("settings").pressClose();
  });

  test("default widgets, keyboard focus, Hide/Show All Widgets, Keep Awake chips, and dynamic extension card actions", async () => {
    let launcherWidgets: string[][] | undefined;
    let widgetsHidden = false;
    const powerCalls: Array<{ method: string; value?: string }> = [];
    const cardTriggers: Array<{ widget: string; actionId: string }> = [];
    let powerState = mockPowerOff();

    const currentProfile = () =>
      makeProfile({
        values: {
          launcher: {
            ...(launcherWidgets ? { widgets: launcherWidgets } : {}),
            widgets_hidden: widgetsHidden,
          },
        },
      });

    const app = await openApp({
      host: {},
      bipNative: {
        "Bip.start": currentProfile,
        "Bip.search": [SAFARI_ROW],
        "Bip.edit": (_sec: string, key: string, value: unknown) => {
          if (key === "widgets") launcherWidgets = value as string[][];
          if (key === "widgets_hidden") widgetsHidden = Boolean(value);
          return currentProfile();
        },
        "Bip.request": (req: { method: string; value?: string }) => {
          if (req.method === "power.status") return powerState;
          if (req.method === "power.start") {
            powerCalls.push(req);
            powerState = { ...powerState, active: true, remaining: 6120, label: "1h 42m", source: "Manual" };
            return powerState;
          }
          if (req.method === "power.extend") {
            powerCalls.push(req);
            powerState = { ...powerState, active: true, remaining: 7920, label: "2h 12m" };
            return powerState;
          }
          return null;
        },
        "Extensions.triggerCardAction": (widget: string, actionId: string) => {
          cardTriggers.push({ widget, actionId });
        },
      },
    });

    await find(app, "role:region[Keep Awake widget]");
    expect(app.shows("role:region[ai-usage/limits widget]")).toBe(true);
    expect(app.shows("role:region[Now Playing widget]")).toBe(false);

    // Keep Awake card chips fit without clipping
    const cardBox = app.layout("role:region[Keep Awake widget]")!;
    for (const chip of [
      "label:Keep Awake for 30m",
      "label:Keep Awake for 1h",
      "label:Keep Awake for 2h",
      "label:Keep Awake for 4h",
      "label:Keep Awake indefinitely",
      "label:Extend Keep Awake by 30 minutes (start a session first)",
    ]) {
      const box = app.layout(chip)!;
      expect(box.clipped || box.hidden).toBe(false);
      expect(box.x + box.width).toBeLessThanOrEqual(cardBox.x + cardBox.width + 1);
    }

    // +30m is disabled while Off
    await expect(app.press("label:Extend Keep Awake by 30 minutes (start a session first)")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
    expect(powerCalls).toEqual([]);

    // Keyboard navigation between widgets and action panel
    await app.keyboard.press("up");
    await app.keyboard.press("right");
    await app.keyboard.press("mod+k");
    await find(app, "Start Keep Awake");
    expect(app.texts()).toContain("Keep Awake for 2 Hours");
    expect(app.texts()).toContain("Make Larger");
    expect(app.shows("label:Remove Widget icon")).toBe(true);

    await app.keyboard.press("escape");
    await app.keyboard.press("left");
    await app.keyboard.press("mod+k");
    await find(app, "Open Widget");
    expect(app.texts()).toContain("Make Smaller");
    expect(app.texts()).not.toContain("Keep Awake for 2 Hours");
    expect(app.texts()).not.toContain("Show in Finder");

    // Widget Settings action opens Widgets stage
    await app.press("Widget Settings");
    await find(app, "role:region[Widgets layout stage]");
    await app.window("settings").pressClose();

    // Dynamic extension card actions via host launcher-event
    await app.host.send("launcher-event", {
      kind: "card-actions",
      widget: "ai-usage/limits",
      actions: [
        { id: "codex", label: "Open Codex Usage", shortcut: "mod+1" },
        { id: "antigravity", label: "Open Antigravity Usage", shortcut: "mod+2" },
        { id: "refresh", label: "Refresh AI Limits", shortcut: "mod+r" },
      ],
    });
    await app.keyboard.press("mod+k");
    await find(app, "Open Codex Usage");
    expect(app.texts()).toContain("Open Antigravity Usage");
    expect(app.texts()).toContain("Refresh AI Limits");
    await app.press("Refresh AI Limits");
    await app.keyboard.press("mod+2");
    await app.keyboard.press("enter");
    expect(cardTriggers).toEqual([
      { widget: "ai-usage/limits", actionId: "refresh" },
      { widget: "ai-usage/limits", actionId: "antigravity" },
      { widget: "ai-usage/limits", actionId: "codex" },
    ]);

    // Start Keep Awake 2h and extend +30m
    await app.press("label:Keep Awake for 2h");
    await find(app, "1h 42m");
    await app.press("label:Extend Keep Awake by 30 minutes");
    await find(app, "2h 12m");
    expect(powerCalls).toEqual([
      { method: "power.start", value: "2h" },
      { method: "power.extend", value: "30m" },
    ]);

    // Down returns to suggestion list; Hide/Show All Widgets works
    await app.keyboard.press("down");
    await app.keyboard.press("mod+k");
    await find(app, "Show in Finder");
    expect(app.texts()).not.toContain("Make Larger");
    await app.keyboard.press("escape");

    await app.keyboard.press("up");
    await app.keyboard.press("mod+k");
    await app.press("Hide All Widgets");
    await findGone(app, "role:region[ai-usage/limits widget]");

    await app.keyboard.press("mod+k");
    await app.press("Show All Widgets");
    await find(app, "role:region[ai-usage/limits widget]");
    expect(app.shows("role:region[Keep Awake widget]")).toBe(true);

    // Typing hides widgets
    await app.type(SEARCH_INPUT, "safari");
    await find(app, "Safari");
    expect(app.texts()).not.toContain("Keep Awake");
  });

  test("timed Keep Awake queries use matching actions and Settings validates 24-hour times", async () => {
    const app = await openApp({ realKernel: true });
    await find(app, "Suggestions");

    const queries: Array<[string, string, string, string]> = [
      ["keep awake 2h", "Keep Awake · 2h", "Start", "Extend"],
      ["keep awake until 18:15", "Keep Awake · until 18:15", "Start", "Extend"],
      ["keep awake extend 15m", "Extend Keep Awake by 15m", "Extend", "Start"],
    ];
    for (const [q, title, hasAction, lacksAction] of queries) {
      await app.type(SEARCH_INPUT, q);
      await find(app, title);
      await app.keyboard.press("mod+k");
      await find(app, "label:Actions");
      expect(app.shows(`label:Actions >> text:${hasAction}`)).toBe(true);
      expect(app.shows(`label:Actions >> text:${lacksAction}`)).toBe(false);
      await app.keyboard.press("escape");
      await app.clear(SEARCH_INPUT);
    }

    await app.type(SEARCH_INPUT, "keep awake settings");
    await find(app, "Keep Awake Settings");
    await app.keyboard.press("mod+k");
    await find(app, "label:Actions");
    expect(app.shows("label:Actions >> text:Open")).toBe(true);
    expect(app.shows("label:Actions >> text:Start")).toBe(false);
    await app.keyboard.press("escape");

    await app.keyboard.press("enter");
    await find(app, "Allow the display to sleep");
    await app.type("label:HH:MM", "26:42");
    await app.press("Start");
    await find(app, "Enter a 24-hour time, like 18:30.");

    await app.window("settings").pressClose();
    await find(app, "Keep Awake Settings");
  });

  test("script icons render emoji, monochrome names, data URIs, and async local images", async () => {
    const tinyPng = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
    const app = await openApp({
      bipNative: {
        "Bip.icon": (id: string) => (id === "cmd:local-img" ? tinyPng : null),
        "Bip.search": [
          { id: "cmd:emoji", label: "Deploy", kind: "Script", group: "Results", actions: ["run"], target: "", icon: "🚀" },
          { id: "cmd:mono", label: "Lint", kind: "Script", group: "Results", actions: ["run"], target: "", icon: "terminal" },
          { id: "cmd:img", label: "Build", kind: "Script", group: "Results", actions: ["run"], target: "", icon: tinyPng },
          { id: "cmd:local-img", label: "Helium", kind: "Script", group: "Results", actions: ["run"], target: "", icon: "/tmp/helium.png" },
        ],
      },
    });

    await find(app, "Deploy");
    expect(app.shows("label:Emoji icon 🚀")).toBe(true);
    expect(app.shows("label:Script icon terminal")).toBe(true);
    expect(app.shows("label:Script image cmd:img")).toBe(true);
    await find(app, "label:Script image cmd:local-img");
  });

  test("Script Prompt validates up to 3 arguments, displays Running/Failed output, and bip:// Links confirm cleanly", async () => {
    const submittedArgs: string[][] = [];
    const linkCalls: Array<[string, string]> = [];

    const app = await openApp({
      bipNative: {
        "Bip.search": [
          { id: "cmd:release", label: "Release", kind: "Script", group: "Suggestions", actions: ["run"], target: "" },
          { id: "cmd:review", label: "Review captions", kind: "Script", group: "Suggestions", actions: ["run"], target: "" },
          { id: "cmd:report", label: "Caption report", kind: "Script", group: "Suggestions", actions: ["run"], target: "" },
        ],
        "Bip.runCommand": (id: string, _q: string, args: string[]) => {
          if (id === "cmd:review") return { kind: "running", output: "Processing Night sky/en…" };
          if (id === "cmd:report") throw new Error("exit status: 9\nMissing caption 50");
          if (args.length === 0) {
            return { kind: "arguments", labels: ["Env", "Branch", "Tag", "IgnoredFourth"] };
          }
          submittedArgs.push(args);
          if (args[0] === "fail") throw new Error("Release script failed");
          return { kind: "done", mode: "output", output: `Released ${args.join(":")}` };
        },
        "Bip.link": (url: string, decision: string) => {
          linkCalls.push([url, decision]);
          if (decision === "check") return { kind: "confirm", token: "tok-1", message: "Run Release?" };
          if (decision === "cancel:tok-1") throw new Error("Link expired");
          return null;
        },
      },
    });

    await find(app, "Release");

    // 1. Arguments capped at 3, Run disabled initially, whitespace validation, success + error
    await app.press("Release");
    await find(app, "label:Env");
    expect(app.shows("label:Branch")).toBe(true);
    expect(app.shows("label:Tag")).toBe(true);
    expect(app.shows("label:IgnoredFourth")).toBe(false);
    expect(app.enabled("Run")).toBe(false);

    await app.type("label:Env", "prod");
    await app.submit("label:Env");
    await app.type("label:Branch", "   ");
    await app.submit("label:Branch");
    expect(app.texts()).toContain("Required: Branch");

    await app.clear("label:Branch");
    await app.type("label:Branch", "main");
    await app.submit("label:Branch");
    await app.type("label:Tag", "v1.0");
    await app.submit("label:Tag");
    await find(app, "Released prod:main:v1.0");
    expect(app.texts()).toContain("Finished");
    const status = app.layout("text:Finished")!;
    expect(status.x + status.width).toBeLessThan(app.layout("label:Close palette")!.x);
    expect(submittedArgs).toEqual([["prod", "main", "v1.0"]]);
    await app.keyboard.press("escape");
    await find(app, SEARCH_INPUT);

    // Failed script shows Failed + Done clears error
    await app.press("Caption report");
    await find(app, "Failed");
    expect(app.texts().some(t => t.includes("exit status: 9") && t.includes("Missing caption 50"))).toBe(true);
    await app.press("Done");
    await find(app, SEARCH_INPUT);
    expect(app.texts().some(t => t.includes("Missing caption"))).toBe(false);

    // Running script output
    await app.press("Review captions");
    await find(app, "Running…");
    expect(app.texts()).toContain("Processing Night sky/en…");
    await app.keyboard.press("escape");
    await find(app, SEARCH_INPUT);

    // bip:// Link confirmation: Escape swallows expired cancel, Run Once, Always Allow
    await app.openWithUrl("bip://run/cmd:release");
    await find(app, "Open this Bip link?");
    await app.keyboard.press("escape");
    await findGone(app, "Open this Bip link?");
    expect(app.texts().some(t => t.includes("Link expired"))).toBe(false);

    await app.openWithUrl("bip://run/cmd:release");
    await find(app, "Open this Bip link?");
    await app.press("Run Once");
    await findGone(app, "Open this Bip link?");

    await app.openWithUrl("bip://run/cmd:release");
    await find(app, "Open this Bip link?");
    await app.press("Always Allow");
    await findGone(app, "Open this Bip link?");

    expect(linkCalls).toEqual([
      ["bip://run/cmd:release", "check"],
      ["bip://run/cmd:release", "cancel:tok-1"],
      ["bip://run/cmd:release", "check"],
      ["bip://run/cmd:release", "once:tok-1"],
      ["bip://run/cmd:release", "check"],
      ["bip://run/cmd:release", "always:tok-1"],
    ]);
  });

  test("Restart to Update banner appears for OTA patches and whole-app updates and runs restart sequence", async () => {
    const otaSteps: string[] = [];
    const otaApp = await openApp({
      bipNative: {
        "Bip.start": makeProfile({ values: { updates: { mode: "ask" } } }),
        "Bip.search": [SAFARI_ROW],
        "Bip.request": (req: { method: string; force?: boolean }) => {
          if (req.method === "updates.status") return { mode: "ask", checkDue: true };
          if (req.method === "updates.restart") {
            otaSteps.push(`rpc:updates.restart:force=${String(req.force)}`);
            return { ready: true };
          }
          if (req.method === "power.status") return mockPowerOff();
          return { skipped: false };
        },
      },
      modules: {
        "nsh/updater": {
          checkForPackage: async () => ({ version: "0.1.0", build: 42, notes: "UI fix" }),
          downloadPackage: async () => { otaSteps.push("downloadPackage"); },
          restartToPackage: async () => { otaSteps.push("restartToPackage"); },
          checkForUpdate: async () => null,
        },
      },
    });

    await find(otaApp, "label:Restart to Update (Patch #42)");
    expect(otaApp.texts()).toContain("Restart to Update");
    expect(otaApp.texts()).toContain("Patch #42");

    await otaApp.type(SEARCH_INPUT, "safari");
    expect(otaApp.shows("label:Restart to Update (Patch #42)")).toBe(false);
    await otaApp.clear(SEARCH_INPUT);
    await otaApp.type(SEARCH_INPUT, "update");
    expect(otaApp.shows("label:Restart to Update (Patch #42)")).toBe(true);
    await otaApp.clear(SEARCH_INPUT);
    await otaApp.type(SEARCH_INPUT, "restart");
    expect(otaApp.shows("label:Restart to Update (Patch #42)")).toBe(true);

    await otaApp.press("label:Restart to Update (Patch #42)");
    expect(otaSteps).toEqual(["downloadPackage", "rpc:updates.restart:force=true", "restartToPackage"]);

    // Whole-app update fallback
    const appSteps: string[] = [];
    const shellApp = await openApp({
      bipNative: {
        "Bip.start": makeProfile({ values: { updates: { mode: "ask" } } }),
        "Bip.search": [SAFARI_ROW],
        "Bip.request": (req: { method: string; force?: boolean }) => {
          if (req.method === "updates.status") return { mode: "ask", checkDue: true };
          if (req.method === "updates.restart") {
            appSteps.push(`rpc:updates.restart:force=${String(req.force)}`);
            return { ready: true };
          }
          if (req.method === "power.status") return mockPowerOff();
          return { skipped: false };
        },
      },
      modules: {
        "nsh/updater": {
          checkForPackage: async () => null,
          checkForUpdate: async () => ({ version: "0.3.0", notes: "Shell upgrade", url: "https://example.com", canInstall: true, shell: true }),
          downloadUpdate: async () => { appSteps.push("downloadUpdate"); },
          installAndRestart: async () => { appSteps.push("installAndRestart"); },
        },
      },
    });

    await find(shellApp, "label:Restart to Update (v0.3.0)");
    await shellApp.press("label:Restart to Update (v0.3.0)");
    expect(appSteps).toEqual(["downloadUpdate", "rpc:updates.restart:force=true", "installAndRestart"]);
  });
});
