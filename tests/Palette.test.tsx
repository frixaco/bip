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
  await app.keyboard.press("escape");
  expect(app.texts()).not.toContain("Show in Finder");
  await app.keyboard.press("escape");
  await app.waitFor("Suggestions");
});

test("a calculator answer can become the next query", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "10kg + 500g");
  await app.waitFor("10.5 kg");
  await app.press("id:actions");
  await app.press("Use Answer in Search");
  await app.type("id:palette", " in g");
  await app.waitFor("10,500 g");
  await app.clear("id:palette");
  await app.type("id:palette", "zzqvvzzqvv");
  await app.waitFor("No results");
  expect(app.texts()).not.toContain("Actions");
});
