import { expect, open, test } from "nsh/test";

async function picker() {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "search emoji");
  await app.waitFor("Search Emoji");
  await app.press("Search Emoji");
  await app.waitFor("id:emoji:😀");
  return app;
}

test("a short final row is reachable and Up returns to the original column", async () => {
  const app = await picker();
  await app.type("id:emoji", "cat");
  await app.waitFor("id:emoji:🐱");
  await app.hover("id:emoji:🐱");
  expect(app.texts()).toContain("cat face");
  await app.keyboard.press("down");
  expect(app.accessibility("id:emoji:🈸")?.selected).toBe(true);
  await app.keyboard.press("up");
  expect(app.texts()).toContain("cat face");
  await app.keyboard.press("left");
  await app.hover("id:emoji:🐱");
  expect(app.texts()).toContain("cat face");
});

test("pinning a second emoji keeps it selected, even when unpinned back below the fold", async () => {
  const app = await picker();
  await app.hover("id:emoji:😀");
  await app.hover("id:emoji");
  await app.keyboard.press("mod+.");
  await app.waitFor("Pinned · grinning face");
  for (let i = 0; i < 8; i++) await app.keyboard.press("down");
  await app.waitFor("slightly frowning face");
  await app.keyboard.press("mod+.");
  await app.waitFor("label:slightly frowning face, pinned");
  expect(app.texts()).toContain("Pinned · slightly frowning face");
  await app.keyboard.press("mod+.");
  await app.waitFor("text:slightly frowning face");
  expect(app.layout("id:emoji:🙁")?.clipped).toBe(false);
  await app.keyboard.press("mod+e");
  await app.waitFor("id:emoji-keywords");
  await app.type("id:emoji-keywords", "dejected");
  await app.press("id:emoji-save");
  await app.waitFor("id:emoji-editor", { state: "gone" });
  expect(app.texts()).toContain("slightly frowning face");
  await app.type("id:emoji", "dejected");
  await app.waitFor("id:emoji:🙁");
  await app.keyboard.press("mod+e");
  await app.waitFor("id:emoji-keywords");
  expect(app.value("id:emoji-keywords")).toBe("dejected");
  await app.clear("id:emoji-keywords");
  await app.submit("id:emoji-keywords");
  await app.waitFor("No results");
  expect(app.shows("id:actions")).toBe(false);
});

test("clearing a miss restores search focus and the tone submenu identifies its action", async () => {
  const app = await picker();
  await app.type("id:emoji", "zzqvvzzqvv");
  await app.waitFor("No results");
  await app.press("id:clear-search");
  await app.keyboard.press("t");
  expect(app.value("id:emoji")).toBe("t");
  await app.type("id:emoji", "humbs up");
  await app.waitFor("text:thumbs up");
  await app.keyboard.press("mod+k");
  await app.press("Copy with Skin Tone…");
  await app.waitFor("Copy with Skin Tone · thumbs up");
  expect(app.texts()).toContain("👍🏽  Medium");
  await app.keyboard.press("escape");
  await app.press("Paste with Skin Tone…");
  await app.waitFor("Paste with Skin Tone · thumbs up");
  await app.keyboard.press("mod+k");
  expect(app.shows("id:action-panel")).toBe(false);
  expect(app.value("id:emoji")).toBe("thumbs up");
});
