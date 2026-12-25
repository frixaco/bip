import { expect, open, test } from "nsh/test";

test("search, clear, and narrow the selected app's actions", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "safri");
  await app.waitFor("Safari");
  await app.keyboard.press("mod+k");
  await app.waitFor("Show in Finder");
  expect(app.shows("id:action-icon-reveal")).toBe(true);
  expect(app.shows("id:action-icon-uninstall")).toBe(true);
  await app.type("id:action-panel", "bundle");
  await app.waitFor("Copy Bundle ID");
  expect(app.texts()).not.toContain("Show in Finder");
  await app.keyboard.press("escape");
  await app.waitFor("Show in Finder");
  await app.type("id:action-panel", "zzqqzz");
  await app.waitFor("No actions");
  await app.press("id:clear-actions");
  await app.waitFor("Show in Finder");
  await app.keyboard.press("escape");
  expect(app.texts()).not.toContain("Show in Finder");
  await app.press("id:clear-search");
  await app.waitFor("Suggestions");
  await app.keyboard.press("4");
  await app.waitFor("id:clear-search");
  await app.keyboard.press("escape");
  await app.waitFor("Suggestions");
});

test("a calculator answer uses the clean V5 card and can become the next query", async () => {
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
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "bluetooth");
  await app.waitFor("System Settings");
  await app.keyboard.press("mod+,");
  expect(app.windowIds()).toContain("settings");
  await app.press("id:settings-close");
  expect(app.windowIds()).not.toContain("settings");
  await app.waitFor("System Settings");
  expect(app.texts()).not.toContain("Suggestions");
  for (const [query, option] of [["file search settings", "Search folders"], ["clipboard settings", "Keep unpinned items"]]) {
    await app.clear("id:palette");
    await app.type("id:palette", query);
    await app.keyboard.press("enter");
    await app.waitFor(option);
    await app.press("id:settings-close");
  }
});

test("the V5 default widgets (AI Limits + Keep Awake) and action menus follow keyboard focus", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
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
  await app.waitFor("Set Up AI Limits");
  expect(app.texts()).not.toContain("Keep Awake for 2 Hours");
  await app.waitFor("Make Smaller");
  expect(app.texts()).not.toContain("Show in Finder");
  await app.keyboard.press("escape");
  // AppKit can submit the text field directly, bypassing the Return binding.
  await app.submit("id:palette");
  await app.waitFor("Widget layout");
  await app.press("id:settings-close");
  await app.keyboard.press("down");
  await app.keyboard.press("mod+k");
  await app.waitFor("Show in Finder");
  expect(app.texts()).not.toContain("Make Larger");
  expect(app.texts()).not.toContain("Make Smaller");
  await app.keyboard.press("escape");
  await app.keyboard.press("up");
  await app.keyboard.press("mod+k");
  await app.press("Hide All Widgets");
  await app.waitUntil(() => !app.texts().includes("AI limits"));
  await app.keyboard.press("mod+k");
  await app.waitFor("Show All Widgets");
  await app.press("Show All Widgets");
  await app.waitFor("id:widget-keep-awake");
  await app.waitFor("AI limits");
  await app.type("id:palette", "safari");
  await app.waitFor("Safari");
  expect(app.texts()).not.toContain("Keep Awake");
});

test("timed Keep Awake queries and preferences use different actions", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  for (const [query, title] of [["keep awake 2h", "Keep Awake · 2h"], ["keep awake until 18:15", "Keep Awake · until 18:15"], ["keep awake extend 15m", "Extend Keep Awake by 15m"]]) {
    await app.type("id:palette", query);
    await app.waitFor(title);
    await app.clear("id:palette");
  }
  await app.type("id:palette", "keep awake settings");
  await app.waitFor("Keep Awake Settings");
  await app.keyboard.press("enter");
  await app.waitFor("Allow the display to sleep");
  await app.type("id:power-until", "26:42");
  await app.press("id:power-start-until");
  await app.waitFor("Enter a 24-hour time, like 18:30.");
  await app.press("id:settings-close");
  await app.waitFor("Keep Awake Settings");
});

test("Search Files has its own field and Escape restores the main query", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "search files");
  await app.waitFor("Search Files");
  await app.keyboard.press("enter");
  await app.waitFor("id:back");
  await app.type("id:palette", "blue");
  await app.keyboard.press("escape");
  await app.waitFor("id:back");
  await app.keyboard.press("escape");
  await app.waitFor("Search Files");
  expect(app.texts()).not.toContain("Suggestions");
});

test("V5 home palette has 5-lens strip, no footer bar, help popover, and interactive Servers lens", async () => {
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

  // 5-lens strip: All, Clipboard, Mixer, Files, Servers — no Agents tab.
  expect(app.shows("id:lens-all")).toBe(true);
  expect(app.shows("id:lens-clipboard")).toBe(true);
  expect(app.shows("id:lens-mixer")).toBe(true);
  expect(app.shows("id:lens-files")).toBe(true);
  expect(app.shows("id:lens-servers")).toBe(true);
  expect(app.shows("id:lens-agents")).toBe(false);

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

test("V5 File Search uses reversed 64/36 split with scope selector and single Quick Look button", async () => {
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
  // Reversed 64/36 split: preview rail sits on the right at ~36% width (270px of 748px).
  const previewBox = app.layout("id:file-preview")!;
  expect(previewBox.width).toBe(270);
  expect(previewBox.x).toBeGreaterThan(450);

  await app.press("id:file-quick-look");
  expect(performed).toEqual(["quick-look"]);
});
