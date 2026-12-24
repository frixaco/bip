import { expect, open, test } from "nsh/test";

test("search, clear, and narrow the selected app's actions", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "safri");
  await app.waitFor("Safari");
  await app.keyboard.press("mod+k");
  await app.waitFor("Show in Finder");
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

test("a calculator answer can become the next query", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "10kg + 500g");
  await app.waitFor("10.5 kg");
  await app.press("id:actions");
  await app.waitFor("Copy Unformatted");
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

test("the widget and search action menus follow keyboard focus", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.waitFor("id:widget-now-playing");
  await app.keyboard.press("up");
  await app.keyboard.press("right");
  await app.keyboard.press("mod+k");
  await app.waitFor("Start Keep Awake");
  await app.waitFor("Keep Awake for 2 Hours");
  await app.waitFor("Make Larger");
  await app.keyboard.press("escape");
  await app.keyboard.press("right");
  await app.keyboard.press("mod+k");
  await app.waitFor("Refresh Now Playing");
  await app.type("id:action-panel", "refresh");
  await app.keyboard.press("enter");
  await app.keyboard.press("left");
  await app.keyboard.press("left");
  await app.keyboard.press("mod+k");
  await app.waitFor("Set Up AI Limits");
  expect(app.texts()).not.toContain("Refresh Now Playing");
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
  await app.waitFor("id:widget-now-playing");
  await app.waitFor("AI limits");
  await app.type("id:palette", "safari");
  await app.waitFor("Safari");
  expect(app.texts()).not.toContain("Now Playing");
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
