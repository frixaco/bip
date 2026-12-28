import { expect, open, test } from "nsh/test";
import { matchesRoot, resolveScriptIcon } from "../src/palette/Search";
import { SAFARI_ROW, makeProfile, openApp } from "./helpers";

test("search, clear, and narrow the selected app's actions", async () => {
  const reveal = "Show in Finder";
  const app = await openApp({
    bipNative: {
      "Bip.search": [SAFARI_ROW],
    },
  });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "safri");
  await app.waitFor("Safari");
  await app.keyboard.press("mod+k");
  await app.waitFor(reveal);
  expect(app.shows("id:action-icon-reveal")).toBe(true);
  expect(app.shows("id:action-icon-uninstall")).toBe(true);
  await app.type("id:action-panel", "bundle");
  await app.waitFor("Copy Bundle ID");
  expect(app.texts()).not.toContain(reveal);
  await app.keyboard.press("escape");
  await app.waitFor(reveal);
  await app.type("id:action-panel", "zzqqzz");
  await app.waitFor("No actions");
  await app.press("id:clear-actions");
  await app.waitFor(reveal);
  await app.keyboard.press("escape");
  expect(app.texts()).not.toContain(reveal);
  await app.press("id:clear-search");
  await app.waitFor("Suggestions");
  await app.keyboard.press("4");
  await app.waitFor("id:clear-search");
  await app.keyboard.press("escape");
  await app.waitFor("Suggestions");
});

test("a calculator answer uses the clean calc card and can become the next query", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "10kg + 500g");
  await app.waitFor("10.5 kg");
  expect(app.shows("id:calc-card")).toBe(true);
  expect(app.texts()).not.toContain("Calculator");
  await app.keyboard.press("mod+k");
  await app.waitFor("Copy Unformatted");
  expect(app.shows("id:action-icon-copy")).toBe(true);
  expect(app.texts()).not.toContain("Swap Units");
  await app.press("Use Answer in Search");
  await app.type("id:palette", " in g");
  await app.waitFor("10,500 g");
  await app.keyboard.press("mod+k");
  await app.press("Swap Units");
  await app.waitFor("0.0105 kg");
  await app.clear("id:palette");
  await app.type("id:palette", "zzqvvzzqvv");
  await app.waitFor("No results");
  expect(app.texts()).not.toContain("Actions");
});

test("explicit site search and math errors replace the previous actions", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "gh liquid glass");
  await app.waitFor("GitHub: liquid glass");
  await app.keyboard.press("mod+k");
  await app.waitFor("Copy Link");
  expect(app.texts()).not.toContain("Copy Bundle ID");
  await app.keyboard.press("mod+k");
  await app.clear("id:palette");
  await app.type("id:palette", "1kg + 2m");
  await app.waitFor("Incompatible units");
  await app.keyboard.press("mod+k");
  expect(app.texts()).not.toContain("Copy Link");
  expect(app.texts()).not.toContain("Actions");
});

test("Bip settings opens over a search and returns to that search", async () => {
  const app = await openApp();
  await app.waitFor("Suggestions");
  await app.type("id:palette", "keep awake settings");
  await app.waitFor("Keep Awake Settings");
  await app.keyboard.press("mod+,");
  expect(app.windowIds()).toContain("settings");
  expect(app.window("main").state()?.visible).toBe(true);
  await app.window("settings").pressClose();
  expect(app.windowIds()).not.toContain("settings");
  await app.waitFor("Keep Awake Settings");
  expect(app.texts()).not.toContain("Suggestions");
  for (const [query, option] of [["file search settings", "Search folders"], ["clipboard settings", "Keep unpinned items"]]) {
    await app.clear("id:palette");
    await app.type("id:palette", query);
    await app.keyboard.press("enter");
    await app.waitFor(option);
    await app.window("settings").pressClose();
  }
});

test("default widgets (AI Limits + Keep Awake) and action menus follow keyboard focus", async () => {
  const reveal = "Show in Finder";
  let state = makeProfile();
  const app = await openApp({
    bipNative: {
      "Bip.start": () => state,
      "Bip.search": [SAFARI_ROW],
      "Bip.edit": (group: string, key: string, value: unknown) => {
        if (group === "launcher") {
          state = makeProfile({
            ...state,
            values: { ...state.values, launcher: { ...((state.values.launcher as Record<string, unknown>) ?? {}), [key]: value } },
          });
        }
        return state;
      },
      "Bip.request": ({ method }: { method: string }) => {
        if (method === "power.status") {
          return {
            active: false, paused: false, label: "Off", remaining: null,
            source: "", lid: false, lidReady: false, withheld: false,
            accessibility: true, warning: null,
          };
        }
        return null;
      },
    },
  });
  await app.waitFor("Suggestions");
  await app.waitFor("id:widget-ai-usage/limits");
  await app.waitFor("id:widget-keep-awake");
  expect(app.shows("id:widget-now-playing")).toBe(false);
  await app.keyboard.press("up");
  await app.keyboard.press("right");
  await app.keyboard.press("mod+k");
  await app.waitFor("Start Keep Awake");
  await app.waitFor("Keep Awake for 2 Hours");
  await app.waitFor("Make Larger");
  expect(app.shows("id:action-icon-remove")).toBe(true);
  await app.keyboard.press("escape");
  await app.keyboard.press("left");
  await app.keyboard.press("mod+k");
  await app.waitFor("Open Widget");
  expect(app.texts()).not.toContain("Keep Awake for 2 Hours");
  await app.waitFor("Make Smaller");
  expect(app.texts()).not.toContain(reveal);
  await app.press("Widget Settings");
  await app.waitFor("id:widgets-stage");
  await app.window("settings").pressClose();
  await app.keyboard.press("down");
  await app.keyboard.press("mod+k");
  await app.waitFor(reveal);
  expect(app.texts()).not.toContain("Make Larger");
  expect(app.texts()).not.toContain("Make Smaller");
  await app.keyboard.press("escape");
  await app.keyboard.press("up");
  await app.keyboard.press("mod+k");
  await app.press("Hide All Widgets");
  await app.waitUntil(() => !app.shows("id:widget-ai-usage/limits"));
  await app.keyboard.press("mod+k");
  await app.waitFor("Show All Widgets");
  await app.press("Show All Widgets");
  await app.waitFor("id:widget-keep-awake");
  await app.waitFor("id:widget-ai-usage/limits");
  await app.type("id:palette", "safari");
  await app.waitFor("Safari");
  expect(app.texts()).not.toContain("Keep Awake");
});

test("timed Keep Awake queries and preferences use different actions", async () => {
  const app = await openApp();
  await app.waitFor("Suggestions");

  for (const [query, title, expectedAction, unexpectedAction] of [
    ["keep awake 2h", "Keep Awake · 2h", "Start", "Extend"],
    ["keep awake until 18:15", "Keep Awake · until 18:15", "Start", "Extend"],
    ["keep awake extend 15m", "Extend Keep Awake by 15m", "Extend", "Start"],
  ] as const) {
    await app.type("id:palette", query);
    await app.waitFor(title);
    await app.keyboard.press("mod+k");
    await app.waitFor("id:action-panel");
    const panelTexts = app.texts();
    expect(panelTexts).toContain(expectedAction);
    expect(panelTexts).not.toContain(unexpectedAction);
    await app.keyboard.press("escape");
    await app.clear("id:palette");
  }

  await app.type("id:palette", "keep awake settings");
  await app.waitFor("Keep Awake Settings");
  await app.keyboard.press("mod+k");
  await app.waitFor("id:action-panel");
  expect(app.texts()).toContain("Open");
  expect(app.texts()).not.toContain("Start");
  await app.keyboard.press("escape");

  await app.keyboard.press("enter");
  await app.waitFor("Allow the display to sleep");
  await app.type("id:power-until", "26:42");
  await app.press("id:power-start-until");
  await app.waitFor("Enter a 24-hour time, like 18:30.");
  await app.window("settings").pressClose();
  await app.waitFor("Keep Awake Settings");
});

test("Search Files has its own field and Escape restores the main query", async () => {
  const app = await openApp();
  await app.waitFor("Suggestions");
  await app.type("id:palette", "search files");
  await app.waitFor("Search Files");
  await app.keyboard.press("enter");
  await app.waitFor("id:files-search-icon");
  await app.type("id:palette", "blue");
  await app.keyboard.press("escape");
  await app.waitFor("id:files-search-icon");
  await app.keyboard.press("escape");
  await app.waitFor("Search Files");
  expect(app.texts()).not.toContain("Suggestions");
});

test("home palette has 5-lens strip, no footer bar, help popover, and interactive Servers lens", async () => {
  const stopped: string[] = [];
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { values: {}, bindings: [], sources: {} },
      "Bip.request": ({ method, id }: { method: string; id?: string }) => {
        if (method === "power.status") return null;
        if (method === "servers.list") {
          return [
            { id: "srv-1", name: "next-dev", pid: 4242, port: 3000, url: "http://localhost:3000" },
          ];
        }
        if (method === "servers.stop" && id) {
          stopped.push(id);
          return null;
        }
        return null;
      },
    } },
  });
  await app.waitFor("Suggestions");

  // 5-lens strip: All, Clipboard, Mixer, Files, Servers.
  expect(app.shows("id:lens-all")).toBe(true);
  expect(app.shows("id:lens-clipboard")).toBe(true);
  expect(app.shows("id:lens-mixer")).toBe(true);
  expect(app.shows("id:lens-files")).toBe(true);
  expect(app.shows("id:lens-servers")).toBe(true);

  // No bulky footer bar — replaced by subtle `?` help button that opens shortcuts popover.
  expect(app.shows("id:primary")).toBe(false);
  expect(app.shows("id:actions")).toBe(false);
  expect(app.shows("id:help-button")).toBe(true);
  await app.press("id:help-button");
  await app.waitFor("id:shortcuts-popover");
  await app.press("id:shortcuts-close");
  await app.waitFor("id:shortcuts-popover", { state: "gone" });

  // Switching to Servers lens renders running dev servers and supports Stop.
  await app.press("id:lens-servers");
  await app.waitFor("id:servers-view");
  await app.waitFor("text:localhost:3000");
  await app.press("id:palette-server-stop-srv-1");
  expect(stopped).toEqual(["srv-1"]);

  // Switching back to All lens restores home palette with interactive Keep Awake card chips.
  await app.press("id:lens-all");
  await app.waitFor("Suggestions");
  expect(app.shows("id:widget-keep-awake-toggle")).toBe(true);
  expect(app.shows("id:widget-keep-awake-2h")).toBe(true);
  expect(app.shows("id:widget-keep-awake-extend")).toBe(true);
});

test("File Search uses reversed split with scope selector and single Quick Look button", async () => {
  const performed: string[] = [];
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { files: true, values: { files: { roots: ["~"] } }, bindings: [], sources: {} },
      "Bip.files": () => [{
        id: "file:/Users/demo/docs/DESIGN.md",
        label: "DESIGN.md",
        kind: "File",
        group: "Files",
        actions: ["reveal", "open", "quick-look", "path", "name"],
        target: "/Users/demo/docs/DESIGN.md",
      }],
      "Bip.preview": () => ({
        kind: "md",
        size: 68400,
        modified: "Today, 01:48",
      }),
      "Bip.perform": (_id: string, _query: string, action: string) => {
        performed.push(action);
        return null;
      },
    } },
  });
  await app.waitFor("Suggestions");
  await app.press("id:lens-files");
  await app.waitFor("id:file-preview");
  await app.waitFor("DESIGN.md");
  await app.waitFor("MD file");
  await app.waitFor("Today, 01:48");
  expect(app.shows("id:file-scope")).toBe(true);
  expect(app.shows("id:file-quick-look")).toBe(true);
  expect(app.shows("id:primary")).toBe(false);
  expect(app.shows("id:actions")).toBe(false);
  // No duplicate "Size" metadata row in preview rail.
  expect(app.texts()).not.toContain("Size");
  // Reversed split: preview rail sits on the right side of the palette without overlapping the list.
  const paletteBox = app.layout("id:palette")!;
  const previewBox = app.layout("id:file-preview")!;
  expect(previewBox.width).toBeGreaterThan(200);
  expect(previewBox.width).toBeLessThan(paletteBox.width * 0.5);
  expect(previewBox.x).toBeGreaterThan(paletteBox.width * 0.5);

  await app.press("id:file-quick-look");
  expect(performed).toEqual(["quick-look"]);
});

test("calculator Recent answers strip duplicate equations, stay clear of ⌘K popover, and run actions", async () => {
  const writes: [string, boolean][] = [];
  const remembered: [string, string][] = [];
  let refreshedRates = 0;
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { values: {}, bindings: [], sources: {} },
        "Bip.calculations": () => [
          {
            id: "calc.history:1",
            label: "15% tip on $8 = 9.20 USD",
            kind: "Answer",
            group: "Calculator History",
            actions: ["copy", "use"],
            target: "9.20 USD",
          },
          {
            id: "calc.history:2",
            label: "2^32 = 4,294,967,296",
            kind: "Answer",
            group: "Calculator History",
            actions: ["copy", "use"],
            target: "4,294,967,296",
          },
        ],
        "Bip.remember": (query: string, answer: string) => { remembered.push([query, answer]); },
        "Bip.write": (text: string, paste: boolean) => { writes.push([text, paste]); return null; },
        "Bip.rates": () => { refreshedRates++; return null; },
      },
    },
  });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "10kg + 500g");
  await app.waitFor("10.5 kg");
  await app.waitFor("id:calc-recent");
  // Expression and answer are rendered separately without duplicating "= 9.20 USD".
  expect(app.texts()).toContain("15% tip on $8");
  expect(app.texts()).toContain("9.20 USD");
  expect(app.texts()).not.toContain("15% tip on $8 = 9.20 USD");
  expect(app.texts()).not.toContain("Calculator");

  // Opening ⌘K shifts calc-recent left so the popover does not cover Recent answers.
  await app.keyboard.press("mod+k");
  await app.waitFor("id:action-panel");
  const recentBox = app.layout("id:calc-recent")!;
  const panelBox = app.layout("id:action-panel")!;
  expect(recentBox.x + recentBox.width).toBeLessThanOrEqual(panelBox.x);

  // Refresh Rates action works from ⌘K.
  await app.press("id:action-panel >> Refresh Rates");
  await app.waitUntil(() => refreshedRates === 1);

  // Calculator History opens the calc.history view cleanly and Escape returns.
  await app.keyboard.press("mod+k");
  await app.press("id:action-panel >> Calculator History");
  await app.waitFor("15% tip on $8 = 9.20 USD");
  await app.keyboard.press("escape");
  await app.waitFor("id:calc-recent");

  // Pressing a Recent row puts its answer into the search box.
  await app.press("id:calc-recent-calc.history:2");
  await app.type("id:palette", " + 4");
  await app.waitFor("4,294,967,300");

  // Copy Equation remembers the calculation without dismissing the palette.
  await app.keyboard.press("mod+k");
  await app.press("id:action-panel >> Copy Equation");
  await app.waitUntil(() => writes.length === 1);
  expect(writes[0]).toEqual(["4,294,967,296 + 4 = 4,294,967,300", false]);
  expect(remembered[0]).toEqual(["4,294,967,296 + 4", "4,294,967,300"]);
  expect(app.window("main").state()?.visible).toBe(true);
});

test("script # bip.icon renders emoji, monochrome icon names, and local image paths", async () => {
  expect(resolveScriptIcon("🚀")).toEqual({ kind: "emoji", text: "🚀" });
  expect(resolveScriptIcon("terminal")).toEqual({ kind: "icon", name: "terminal" });
  expect(resolveScriptIcon("rocket")).toEqual({ kind: "icon", name: "sparkles" });
  expect(resolveScriptIcon("globe.americas")).toEqual({ kind: "icon", name: "globe" });
  expect(resolveScriptIcon("network")).toEqual({ kind: "icon", name: "globe" });
  expect(resolveScriptIcon("custom-unknown")).toEqual({ kind: "icon", name: "terminal" });
  expect(resolveScriptIcon("/Users/demo/.config/bip/commands/icons/helium.png")).toEqual({
    kind: "image",
    src: "/Users/demo/.config/bip/commands/icons/helium.png",
  });
  expect(resolveScriptIcon("badge.svg")).toEqual({ kind: "image", src: "badge.svg" });
  expect(resolveScriptIcon(undefined)).toBeNull();

  // 1x1 transparent PNG data URI (renders without requiring capabilities.fs.read in nsh.json).
  const tinyPng = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
  expect(resolveScriptIcon(tinyPng)).toEqual({ kind: "image", src: tinyPng });

  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { values: {}, bindings: [], sources: {} },
        "Bip.icon": (id: string) => (id === "cmd:local-img" ? tinyPng : null),
        "Bip.search": [
          { id: "cmd:emoji", label: "Deploy Emoji", kind: "Script", group: "Results", actions: ["run"], target: "/tmp/emoji", icon: "🚀" },
          { id: "cmd:mono", label: "Deploy Mono", kind: "Script", group: "Results", actions: ["run"], target: "/tmp/mono", icon: "rocket" },
          { id: "cmd:img", label: "Deploy Image", kind: "Script", group: "Results", actions: ["run"], target: "/tmp/img", icon: tinyPng },
          { id: "cmd:local-img", label: "Deploy Local", kind: "Script", group: "Results", actions: ["run"], target: "/tmp/local", icon: "/tmp/icons/deploy.png" },
        ],
      },
    },
  });
  await app.waitFor("Deploy Emoji");
  expect(app.shows("id:script-icon-emoji-cmd:emoji")).toBe(true);
  expect(app.shows("id:script-icon-name-cmd:mono")).toBe(true);
  expect(app.shows("id:script-icon-image-cmd:img")).toBe(true);
  await app.waitFor("id:script-icon-image-cmd:local-img");
});

test("File Search matchesRoot enforces path boundaries, filters scopes, toggles hidden, and handles unconfigured roots", async () => {
  // Boundary & tilde safety checks.
  expect(matchesRoot("/Users/a/proj/file.txt", "/Users/a/proj")).toBe(true);
  expect(matchesRoot("/Users/a/proj", "/Users/a/proj")).toBe(true);
  expect(matchesRoot("/Users/a/proj2/file.txt", "/Users/a/proj")).toBe(false);
  expect(matchesRoot("/Users/a/proj2", "/Users/a/proj")).toBe(false);
  expect(matchesRoot("/Users/alice/Documents/a.md", "~")).toBe(true);
  expect(matchesRoot("/home/bob/notes.md", "~")).toBe(true);
  expect(matchesRoot("/Volumes/Backup/a.md", "~")).toBe(false);
  expect(matchesRoot("/tmp/scratch.txt", "~")).toBe(false);
  expect(matchesRoot("/Users/alice/Documents/a.md", "~/Documents")).toBe(true);
  expect(matchesRoot("/Users/alice/Documents2/a.md", "~/Documents")).toBe(false);
  expect(matchesRoot("/Users/alice/Work/Documents/a.md", "~/Documents")).toBe(false);
  expect(matchesRoot("/Volumes/Drive/Documents/a.md", "~/Documents")).toBe(false);

  // Multi-root scope filtering, hidden toggle (⇧⌘.), and keyboard nav (⌘Y, ⌘Return, Return).
  const performed: string[] = [];
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": {
          files: true,
          values: { files: { roots: ["~/Documents", "/Volumes/Backup"] } },
          bindings: [],
          sources: {},
        },
        "Bip.files": (_query: string, _browse: boolean, hidden: boolean) => [
          {
            id: "file:/Users/demo/Documents/DESIGN.md",
            label: "DESIGN.md",
            kind: "File",
            group: "Files",
            actions: ["reveal", "open", "quick-look", "hidden", "path", "name"],
            target: "/Users/demo/Documents/DESIGN.md",
          },
          {
            id: "file:/Volumes/Backup/Documents/archive.zip",
            label: "archive.zip",
            kind: "File",
            group: "Files",
            actions: ["reveal", "open", "quick-look", "hidden", "path", "name"],
            target: "/Volumes/Backup/Documents/archive.zip",
          },
          ...(hidden ? [{
            id: "file:/Users/demo/Documents/.env",
            label: ".env",
            kind: "File",
            group: "Files",
            actions: ["reveal", "open", "quick-look", "hidden", "path", "name"],
            target: "/Users/demo/Documents/.env",
          }] : []),
        ],
        "Bip.preview": () => ({ kind: "md", size: 1024, modified: "2026-12-25" }),
        "Bip.perform": (_id: string, _query: string, action: string) => {
          performed.push(action);
          return null;
        },
      },
    },
  });
  await app.waitFor("Suggestions");
  await app.press("id:lens-files");
  await app.waitFor("DESIGN.md");
  await app.waitFor("archive.zip");
  expect(app.shows("id:file-icon-file:/Users/demo/Documents/DESIGN.md")).toBe(true);

  // Filter scope to ~/Documents: /Volumes/Backup/Documents/archive.zip must NOT match!
  await app.press("id:file-scope");
  await app.press("In: Documents");
  await app.waitUntil(() => !app.texts().includes("archive.zip"));
  expect(app.texts()).toContain("DESIGN.md");

  // Toggle hidden files via ⇧⌘.
  await app.keyboard.press("shift+mod+.");
  await app.waitFor(".env");
  expect(app.texts()).toContain("Hidden: On");
  await app.keyboard.press("shift+mod+.");
  await app.waitUntil(() => !app.texts().includes(".env"));

  // Keyboard shortcut: ⌘Y -> quick-look without dismissing the palette.
  await app.keyboard.press("mod+y");
  await app.waitUntil(() => performed.length === 1);
  expect(performed).toEqual(["quick-look"]);
  expect(app.window("main").state()?.visible).toBe(true);

  // Keyboard shortcut: ⌘Return -> open on a fresh Files lens session.
  const openApp = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": {
          files: true,
          values: { files: { roots: ["~/Documents"] } },
          bindings: [],
          sources: {},
        },
        "Bip.files": () => [{
          id: "file:/Users/demo/Documents/DESIGN.md",
          label: "DESIGN.md",
          kind: "File",
          group: "Files",
          actions: ["reveal", "open", "quick-look", "hidden", "path", "name"],
          target: "/Users/demo/Documents/DESIGN.md",
        }],
        "Bip.preview": () => ({ kind: "md", size: 1024, modified: "2026-12-25" }),
        "Bip.perform": (_id: string, _query: string, action: string) => {
          performed.push(action);
          return null;
        },
      },
    },
  });
  await openApp.waitFor("Suggestions");
  await openApp.press("id:lens-files");
  await openApp.waitFor("DESIGN.md");
  await openApp.keyboard.press("mod+enter");
  await openApp.waitUntil(() => performed.length === 2);
  expect(performed).toEqual(["quick-look", "open"]);

  // Unconfigured roots state shows setup prompt and hides scope/hidden controls.
  const unconfigured = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { files: false, values: { files: { roots: [] } }, bindings: [], sources: {} },
      },
    },
  });
  await unconfigured.waitFor("Suggestions");
  await unconfigured.press("id:lens-files");
  await unconfigured.waitFor("Choose which folders to search");
  expect(unconfigured.shows("id:choose-folders")).toBe(true);
  expect(unconfigured.shows("id:file-scope")).toBe(false);
  expect(unconfigured.shows("id:toggle-hidden")).toBe(false);
});

test("Script Prompt validates up to 3 arguments, handles errors and Escape; bip:// Links confirm cleanly", async () => {
  const submitted: string[][] = [];
  const linkCalls: [string, string][] = [];
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { values: {}, bindings: [], sources: {} },
        "Bip.search": [{
          id: "cmd:release",
          label: "Cut Release",
          kind: "Script",
          group: "Results",
          actions: ["run"],
          target: "/tmp/release",
        }],
        "Bip.runCommand": (_id: string, _query: string, args: string[]) => {
          if (!args.length) {
            return { kind: "arguments", labels: ["Env", "Branch", "Tag", "IgnoredFourth"] };
          }
          submitted.push(args);
          if (args[0] === "fail") throw new Error("Release script failed");
          return { kind: "done", mode: "output", output: `Released ${args.join(":")}` };
        },
        "Bip.link": (url: string, decision: string) => {
          linkCalls.push([url, decision]);
          if (decision === "check") {
            return { kind: "confirm", token: "tok-1", message: "Script: \"Cut Release\"\nCommand: \"cmd:release\"" };
          }
          if (decision === "cancel:tok-1") throw new Error("Link expired or changed; open it again");
          if (decision === "once:tok-1" || decision === "always:tok-1") {
            return { kind: "search", text: "approved-query" };
          }
          return null;
        },
      },
    },
  });

  // 1. Script Prompt: caps at 3 argument fields, validates non-empty, submits via Enter, shows output.
  await app.waitFor("Cut Release");
  await app.keyboard.press("enter");
  await app.waitFor("id:arg-0");
  expect(app.shows("id:arg-1")).toBe(true);
  expect(app.shows("id:arg-2")).toBe(true);
  expect(app.shows("id:arg-3")).toBe(false);
  expect(app.enabled("id:submit")).toBe(false);

  await app.type("id:arg-0", "prod");
  await app.keyboard.press("enter");
  await app.type("id:arg-1", "   ");
  await app.keyboard.press("enter");
  await app.waitFor("Required: Branch");
  await app.clear("id:arg-1");
  await app.type("id:arg-1", "main");
  await app.keyboard.press("enter");
  await app.type("id:arg-2", "v1.0");
  await app.keyboard.press("enter");
  await app.waitFor("Released prod:main:v1.0");
  await app.waitFor("Finished");
  expect(submitted).toEqual([["prod", "main", "v1.0"]]);
  await app.keyboard.press("escape");
  await app.waitFor("id:palette");

  // 2. Script error displays cleanly without lingering after Escape.
  await app.keyboard.press("enter");
  await app.waitFor("id:arg-0");
  await app.type("id:arg-0", "fail");
  await app.keyboard.press("enter");
  await app.type("id:arg-1", "main");
  await app.keyboard.press("enter");
  await app.type("id:arg-2", "v2.0");
  await app.keyboard.press("enter");
  await app.waitFor("Failed");
  await app.waitUntil(() => app.texts().some(t => t.includes("Release script failed")));
  await app.keyboard.press("escape");
  await app.waitFor("id:palette");

  // 3. bip:// Links dialog: Cancel via Escape swallows expired cancel error cleanly; Run Once & Always Allow work.
  await app.openWithUrl("bip://run/cmd:release");
  await app.waitFor("Open this Bip link?");
  expect(app.windowIds()).toContain("link");
  expect(app.shows("id:link-cancel")).toBe(true);
  expect(app.shows("id:link-once")).toBe(true);
  expect(app.shows("id:link-always")).toBe(true);
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.windowIds().includes("link"));
  expect(app.texts().some(t => t.includes("Link expired"))).toBe(false);

  await app.openWithUrl("bip://run/cmd:release");
  await app.waitFor("id:link-once");
  await app.press("id:link-once");
  await app.waitUntil(() => !app.windowIds().includes("link"));

  await app.openWithUrl("bip://run/cmd:release");
  await app.waitFor("id:link-always");
  await app.press("id:link-always");
  await app.waitUntil(() => !app.windowIds().includes("link"));

  expect(linkCalls).toEqual([
    ["bip://run/cmd:release", "check"],
    ["bip://run/cmd:release", "cancel:tok-1"],
    ["bip://run/cmd:release", "check"],
    ["bip://run/cmd:release", "once:tok-1"],
    ["bip://run/cmd:release", "check"],
    ["bip://run/cmd:release", "always:tok-1"],
  ]);
});

test("palette search bar and lens strip drag regions stay interactive for typing, clearing, and lens switching", async () => {
  let serverLists = 0;
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { files: true, values: { files: { roots: ["~/Documents"] } }, bindings: [], sources: {} },
        "Bip.search": [SAFARI_ROW],
        "Bip.files": (_q: string, _browse: boolean, hidden: boolean) => [
          {
            id: "file:/Users/demo/Documents/README.md",
            label: "README.md",
            kind: "File",
            group: "Files",
            actions: ["reveal", "open", "quick-look"],
            target: "/Users/demo/Documents/README.md",
          },
          ...(hidden ? [{
            id: "file:/Users/demo/Documents/.gitignore",
            label: ".gitignore",
            kind: "File",
            group: "Files",
            actions: ["reveal", "open", "quick-look"],
            target: "/Users/demo/Documents/.gitignore",
          }] : []),
        ],
        "Bip.preview": () => ({ kind: "md", size: 512, modified: "Today, 12:00" }),
        "Bip.request": ({ method }: { method: string }) => {
          if (method === "servers.list") {
            serverLists++;
            return [{ id: "srv-drag", name: "vite-dev", pid: 9001, port: 5173, url: "http://localhost:5173" }];
          }
          return null;
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  expect(app.shows("id:palette-lens-container")).toBe(true);
  expect(app.layout("id:palette-lens-container")!.height).toBeGreaterThan(0);

  // Typing and clearing inside draggable Command header stay responsive.
  await app.type("id:palette", "safri");
  await app.waitFor("Safari");
  await app.press("id:clear-search");
  await app.waitFor("Suggestions");

  // Switching to Files lens keeps back button, scope dropdown, hidden toggle, and search input clickable.
  await app.press("id:lens-files");
  await app.waitFor("README.md");
  await app.press("id:toggle-hidden");
  await app.waitFor(".gitignore");
  await app.press("id:toggle-hidden");
  await app.waitUntil(() => !app.texts().includes(".gitignore"));

  // Switching to Servers lens keeps filter input, clear button, and refresh icon clickable.
  await app.press("id:lens-servers");
  await app.waitFor("text:localhost:5173");
  await app.type("id:servers-search", "vite");
  await app.waitFor("id:clear-search");
  await app.press("id:clear-search");
  const beforeRefresh = serverLists;
  await app.press("id:servers-refresh");
  await app.waitUntil(() => serverLists > beforeRefresh);

  // Returning to All lens restores home palette and typing.
  await app.press("id:lens-all");
  await app.waitFor("Suggestions");
  await app.type("id:palette", "safari");
  await app.waitFor("Safari");
});

test("Restart to Update row appears for ready OTA patches and app updates and invokes installReadyUpdate", async () => {
  // 1. OTA signed package patch (.nshpkg): shows "Restart to Update" + "Patch #42" on Home & matching queries,
  //    hides on unrelated queries, and calls updates.restart(force: true) + restartToPackage on press.
  const patchEvents: string[] = [];
  const patchApp = await openApp({
    bipNative: {
      "Bip.start": makeProfile({ values: { updates: { mode: "ask" } } }),
      "Bip.search": [SAFARI_ROW],
      "Bip.request": (payload: { method: string; force?: boolean }) => {
        if (payload.method === "updates.status") return { mode: "ask", checkDue: true };
        if (payload.method === "updates.restart") {
          patchEvents.push(`rpc:updates.restart:force=${String(payload.force)}`);
          return null;
        }
        return null;
      },
    },
    modules: {
      "nsh/updater": {
        checkForPackage: async () => ({ version: "0.2.0", build: 42, notes: "Fast patch" }),
        downloadPackage: async () => { patchEvents.push("downloadPackage"); },
        restartToPackage: async () => { patchEvents.push("restartToPackage"); },
        checkForUpdate: async () => null,
      },
    },
  });

  await patchApp.waitFor("id:restart-to-update");
  expect(patchApp.texts()).toContain("Restart to Update");
  expect(patchApp.texts()).toContain("Patch #42");

  // Unrelated query hides the update row; "update" and "restart" queries show it.
  await patchApp.type("id:palette", "safari");
  await patchApp.waitFor("Safari");
  expect(patchApp.shows("id:restart-to-update")).toBe(false);

  await patchApp.clear("id:palette");
  await patchApp.type("id:palette", "update");
  await patchApp.waitFor("id:restart-to-update");

  await patchApp.clear("id:palette");
  await patchApp.type("id:palette", "restart");
  await patchApp.waitFor("id:restart-to-update");

  await patchApp.press("id:restart-to-update");
  await patchApp.waitUntil(() => patchEvents.includes("restartToPackage"));
  expect(patchEvents).toEqual([
    "downloadPackage",
    "rpc:updates.restart:force=true",
    "restartToPackage",
  ]);

  // 2. Whole-app update fallback: shows "v0.3.0" badge and invokes installAndRestart on press.
  const appEvents: string[] = [];
  const fullApp = await openApp({
    bipNative: {
      "Bip.start": makeProfile({ values: { updates: { mode: "ask" } } }),
      "Bip.search": [SAFARI_ROW],
      "Bip.request": (payload: { method: string; force?: boolean }) => {
        if (payload.method === "updates.status") return { mode: "ask", checkDue: true };
        if (payload.method === "updates.restart") {
          appEvents.push(`rpc:updates.restart:force=${String(payload.force)}`);
          return null;
        }
        return null;
      },
    },
    modules: {
      "nsh/updater": {
        checkForPackage: async () => null,
        checkForUpdate: async () => ({
          version: "0.3.0",
          notes: "New shell",
          url: "https://github.com/frixaco/bip/releases/tag/v0.3.0",
          canInstall: true,
          shell: true,
        }),
        downloadUpdate: async () => { appEvents.push("downloadUpdate"); },
        installAndRestart: async () => { appEvents.push("installAndRestart"); },
      },
    },
  });

  await fullApp.waitFor("id:restart-to-update");
  expect(fullApp.texts()).toContain("Restart to Update");
  expect(fullApp.texts()).toContain("v0.3.0");
  await fullApp.press("id:restart-to-update");
  await fullApp.waitUntil(() => appEvents.includes("installAndRestart"));
  expect(appEvents).toEqual([
    "downloadUpdate",
    "rpc:updates.restart:force=true",
    "installAndRestart",
  ]);
});

test("search bar, leading icon, and lens strip keep consistent relative alignment across all 5 lens tabs", async () => {
  const clipEntries = [
    {
      id: 1,
      kind: "text",
      preview: "hello world",
      image: null,
      files: [],
      name: "",
      has_png: false,
      missing: false,
      pinned: false,
      source: "Rex",
      copied_at: Math.floor(Date.now() / 1000) - 60,
      bytes: 11,
      chars: 11,
    },
  ];
  const fileRows = [
    {
      id: "file:/Users/demo/notes.md",
      label: "notes.md",
      kind: "File",
      group: "Files",
      actions: ["open", "quick-look"],
      target: "/Users/demo/notes.md",
    },
  ];
  const app = await openApp({
    bipNative: {
      "Bip.start": makeProfile({ values: { files: { roots: ["~/Documents"] } }, files: true }),
      "Bip.search": [SAFARI_ROW],
      "Bip.clipboard": (action: string) => {
        if (action === "status") {
          return { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 11 };
        }
        if (action === "search") return clipEntries;
        if (action === "content") return "hello world";
        return "";
      },
      "Bip.audio": () => ({
        outputs: [{ id: 1, name: "Speakers", bluetooth: false }],
        selected: 1,
        volume: 50,
        can_set_volume: true,
        muted: false,
        can_mute: true,
        warning: null,
        apps: [],
      }),
      "Bip.files": () => fileRows,
      "Bip.preview": () => ({ kind: "md", size: 42, modified: "Today" }),
      "Bip.request": ({ method }: { method: string }) => {
        if (method === "servers.list") {
          return [{ id: "srv-1", name: "vite", pid: 1001, port: 5173, url: "http://localhost:5173" }];
        }
        return null;
      },
    },
  });

  // 1. Baseline: All tab relative geometry (icon left of input, input above lens strip, no overlap)
  await app.waitFor("Suggestions");
  const allIcon = app.layout("id:all-search-icon")!;
  const allInput = app.layout("label:Search apps, files, or calculate…")!;
  const allLens = app.layout("id:lens-strip")!;
  expect(allIcon).toBeDefined();
  expect(allInput).toBeDefined();
  expect(allLens).toBeDefined();
  expect(allIcon.x).toBeGreaterThan(0);
  expect(allIcon.x + allIcon.width).toBeLessThan(allInput.x);
  expect(allInput.height).toBeGreaterThan(30);
  expect(allLens.height).toBeGreaterThan(24);
  expect(allInput.y + allInput.height).toBeLessThanOrEqual(allLens.y);

  // 2. Clipboard tab (enabled)
  await app.press("id:lens-clipboard");
  await app.waitFor("id:history-preview");
  expect(app.shows("id:history-back")).toBe(false);
  const clipIcon = app.layout("id:history-search-icon")!;
  const clipInput = app.layout("label:Search clipboard")!;
  const clipLens = app.layout("id:lens-strip")!;
  const clipPreview = app.layout("id:history-preview")!;
  const clipRow = app.layout("id:history-1")!;
  expect(clipIcon.x).toBe(allIcon.x);
  expect(clipIcon.y).toBe(allIcon.y);
  expect(clipInput.x).toBe(allInput.x);
  expect(clipInput.y).toBe(allInput.y);
  expect(clipInput.height).toBe(allInput.height);
  expect(clipLens.x).toBe(allLens.x);
  expect(clipLens.y).toBe(allLens.y);
  expect(clipLens.height).toBe(allLens.height);
  expect(clipPreview.y).toBeGreaterThanOrEqual(clipLens.y + clipLens.height);
  expect(clipRow.y).toBeGreaterThanOrEqual(clipLens.y + clipLens.height);

  // 3. Mixer tab
  await app.press("id:lens-mixer");
  await app.waitFor("id:mixer-master");
  expect(app.shows("id:mixer-back")).toBe(false);
  const mixerBar = app.layout("id:mixer-bar")!;
  const mixerIcon = app.layout("id:mixer-header-icon")!;
  const mixerTitle = app.layout("id:mixer-header-title")!;
  const mixerLens = app.layout("id:lens-strip")!;
  const mixerMaster = app.layout("id:mixer-master")!;
  expect(mixerBar.y + mixerBar.height).toBeLessThanOrEqual(mixerLens.y);
  expect(mixerIcon.x).toBe(allIcon.x);
  expect(mixerIcon.y).toBe(allIcon.y);
  expect(mixerTitle.x).toBe(allInput.x);
  expect(mixerLens.x).toBe(allLens.x);
  expect(mixerLens.y).toBe(allLens.y);
  expect(mixerLens.height).toBe(allLens.height);
  expect(mixerMaster.y).toBeGreaterThanOrEqual(mixerLens.y + mixerLens.height);

  // 4. Files tab
  await app.press("id:lens-files");
  await app.waitFor("id:files-search-icon");
  await app.waitFor("id:file-preview");
  expect(app.shows("id:back")).toBe(false);
  const filesIcon = app.layout("id:files-search-icon")!;
  const filesInput = app.layout("label:Search files and folders…")!;
  const filesLens = app.layout("id:lens-strip")!;
  const filePreview = app.layout("id:file-preview")!;
  expect(filesIcon.x).toBe(allIcon.x);
  expect(filesIcon.y).toBe(allIcon.y);
  expect(filesInput.x).toBe(allInput.x);
  expect(filesInput.y).toBe(allInput.y);
  expect(filesInput.height).toBe(allInput.height);
  expect(filesLens.x).toBe(allLens.x);
  expect(filesLens.y).toBe(allLens.y);
  expect(filesLens.height).toBe(allLens.height);
  expect(filePreview.y).toBeGreaterThanOrEqual(filesLens.y + filesLens.height);

  // 5. Servers tab
  await app.press("id:lens-servers");
  await app.waitFor("id:servers-view");
  const srvBar = app.layout("id:servers-bar")!;
  const srvIcon = app.layout("id:servers-search-icon")!;
  const srvInput = app.layout("id:servers-search")!;
  const srvLens = app.layout("id:lens-strip")!;
  expect(srvBar.y + srvBar.height).toBeLessThanOrEqual(srvLens.y);
  expect(srvIcon.x).toBe(allIcon.x);
  expect(srvIcon.y).toBe(allIcon.y);
  expect(srvInput.x).toBe(allInput.x);
  expect(srvInput.y).toBe(allInput.y);
  expect(srvInput.height).toBe(allInput.height);
  expect(srvLens.x).toBe(allLens.x);
  expect(srvLens.y).toBe(allLens.y);
  expect(srvLens.height).toBe(allLens.height);

  // 6. Clipboard tab (setup / disabled state)
  const setupApp = await openApp({
    bipNative: {
      "Bip.search": [SAFARI_ROW],
      "Bip.clipboard": (action: string) =>
        action === "status"
          ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
          : [],
    },
  });
  await setupApp.waitFor("Suggestions");
  await setupApp.press("id:lens-clipboard");
  await setupApp.waitFor("id:history-setup");
  expect(setupApp.shows("id:history-back")).toBe(false);
  const setupBar = setupApp.layout("id:history-setup-bar")!;
  const setupIcon = setupApp.layout("id:history-setup-icon")!;
  const setupTitle = setupApp.layout("id:history-setup-title")!;
  const setupLens = setupApp.layout("id:lens-strip")!;
  expect(setupBar.y + setupBar.height).toBeLessThanOrEqual(setupLens.y);
  expect(setupIcon.x).toBe(allIcon.x);
  expect(setupIcon.y).toBe(allIcon.y);
  expect(setupTitle.x).toBe(allInput.x);
  expect(setupLens.x).toBe(allLens.x);
  expect(setupLens.y).toBe(allLens.y);
  expect(setupLens.height).toBe(allLens.height);
});

test("switching between All and Clipboard lenses with async status avoids flashing setup copy", async () => {
  const clipEntries = [
    {
      id: 1,
      kind: "text",
      preview: "hello world",
      image: null,
      files: [],
      name: "",
      has_png: false,
      missing: false,
      pinned: false,
      source: "Rex",
      copied_at: Math.floor(Date.now() / 1000) - 60,
      bytes: 11,
      chars: 11,
    },
  ];
  let resolveStatus: ((v: unknown) => void) | undefined;
  const asyncApp = await openApp({
    bipNative: {
      "Bip.search": [SAFARI_ROW],
      "Bip.clipboard": (action: string) => {
        if (action === "status") {
          return new Promise(r => { resolveStatus = r; });
        }
        if (action === "search") return clipEntries;
        if (action === "content") return "hello world";
        return "";
      },
    },
  });
  await asyncApp.waitFor("Suggestions");
  await asyncApp.press("id:lens-clipboard");
  await asyncApp.waitFor("id:history-lens-container");
  // While status is still pending on first open, never flash setup title or "Checking access…"
  expect(asyncApp.texts()).not.toContain("Clipboard History");
  expect(asyncApp.texts()).not.toContain("Checking access…");
  expect(asyncApp.texts()).toContain("Search clipboard…");
  resolveStatus?.({ enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 11 });
  await asyncApp.waitFor("id:history-1");

  // Switch back to All and then back to Clipboard: cached status + entries mount id:history immediately even before fresh status resolves
  await asyncApp.press("id:lens-all");
  await asyncApp.waitFor("Suggestions");
  await asyncApp.press("id:lens-clipboard");
  await asyncApp.waitFor("id:history-1");
  expect(asyncApp.shows("id:history-setup")).toBe(false);
  expect(asyncApp.texts()).not.toContain("Clipboard History");
  resolveStatus?.({ enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 11 });
});

test("root search dotfile toggle, Hide Hidden Files action, and preview byte/KB size formatting", async () => {
  const fileSizes: Record<string, { kind: string; size: number }> = {
    "file:/Users/demo/Documents/.xylophora.md": { kind: "md", size: 0 },
    "file:/Users/demo/Documents/Quartz.md": { kind: "md", size: 1 },
    "file:/Users/demo/Studio/Quartz.md": { kind: "md", size: 1500 },
  };
  const app = await openApp({
    bipNative: {
      "Bip.start": makeProfile({ files: true, values: { files: { roots: ["~/Documents", "~/Studio"] } } }),
      "Bip.search": [],
      "Bip.files": (query: string, _browse: boolean, hidden: boolean) => {
        const q = query.trim().toLowerCase();
        const rows = [];
        if (hidden && (!q || ".xylophora.md".includes(q))) {
          rows.push({
            id: "file:/Users/demo/Documents/.xylophora.md",
            label: ".xylophora.md",
            kind: "File",
            group: "Files",
            actions: ["reveal", "open", "hidden"],
            target: "/Users/demo/Documents/.xylophora.md",
          });
        }
        if (!q || "quartz.md".includes(q)) {
          rows.push(
            {
              id: "file:/Users/demo/Documents/Quartz.md",
              label: "Quartz.md",
              kind: "File",
              group: "Files",
              actions: ["reveal", "open", "hidden"],
              target: "/Users/demo/Documents/Quartz.md",
            },
            {
              id: "file:/Users/demo/Studio/Quartz.md",
              label: "Quartz.md",
              kind: "File",
              group: "Files",
              actions: ["reveal", "open", "hidden"],
              target: "/Users/demo/Studio/Quartz.md",
            },
          );
        }
        return rows;
      },
      "Bip.preview": (id: string) => fileSizes[id] ?? { kind: "txt", size: 6 },
    },
  });

  await app.waitFor("id:palette");
  await app.type("id:palette", "xylophora");
  await app.waitFor("No results");
  await app.keyboard.press("shift+mod+.");
  await app.waitFor(".xylophora.md");
  await app.keyboard.press("mod+k");
  await app.press("Hide Hidden Files");
  await app.waitFor("No results");

  // Files lens shows parent folder disambiguation and singular/plural/KB sizes in preview.
  await app.press("id:clear-search");
  await app.press("id:lens-files");
  await app.type("id:palette", "quartz");
  await app.waitFor("Documents");
  await app.waitFor("Studio");
  await app.waitFor("MD file");
  await app.waitFor("1 byte");
  await app.keyboard.press("down");
  await app.waitFor("1.5 KB");

  await app.clear("id:palette");
  await app.type("id:palette", "xylophora");
  await app.waitFor("No matching files or folders");
  await app.press("id:toggle-hidden");
  await app.waitFor(".xylophora.md");
  await app.waitFor("0 bytes");
});

test("Script Prompt displays Running output and Done clears failed script errors from search", async () => {
  const app = await openApp({
    bipNative: {
      "Bip.search": [
        {
          id: "cmd:review",
          label: "Review captions",
          kind: "Script",
          group: "Results",
          actions: ["run"],
          target: "/tmp/review",
        },
        {
          id: "cmd:report",
          label: "Caption report",
          kind: "Script",
          group: "Results",
          actions: ["run"],
          target: "/tmp/report",
        },
      ],
      "Bip.runCommand": (id: string) => {
        if (id === "cmd:report") {
          throw new Error("exit status: 9\nMissing caption 50");
        }
        return { kind: "running", output: "Processing Night sky/en…" };
      },
    },
  });

  await app.waitFor("Review captions");
  await app.keyboard.press("enter");
  await app.waitFor("Running…");
  await app.waitFor("Processing Night sky/en…");
  await app.keyboard.press("escape");
  await app.waitFor("id:palette");

  await app.press("Caption report");
  await app.waitFor("Failed");
  await app.waitFor("Done");
  await app.waitUntil(() => app.texts().some(t => t.includes("exit status: 9") && t.includes("Missing caption 50")));
  await app.press("Done");
  await app.waitFor("id:palette");
  expect(app.texts().some(t => t.includes("Missing caption"))).toBe(false);
});
