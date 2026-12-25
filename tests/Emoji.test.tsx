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

test("preferred skin tone persists across reopen and launch and previews in grid", async () => {
  const app = await open("../App.tsx", {
    platform: "macos",
    storage: { "bip.emoji.skinTone": "2" },
  });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "search emoji");
  await app.waitFor("Search Emoji");
  await app.press("Search Emoji");
  await app.waitFor("id:emoji:👍");

  // Restores persisted Medium tone from Storage and previews 👍🏽 in the grid
  await app.type("id:emoji", "thumbs up");
  await app.waitFor("id:emoji:👍");
  await app.waitUntil(() => app.texts().includes("👍🏽"));
  expect(app.texts()).toContain("Medium");
  expect(app.shows("id:primary")).toBe(false);
  expect(app.shows("id:actions")).toBe(false);
  expect(app.texts().includes("•")).toBe(false);

  // Switch to Dark tone, verify persisted in Storage, exit with Esc×2 and reopen
  await app.press("id:emoji-tone-picker");
  await app.waitFor("Dark");
  await app.press("Dark");
  await app.waitUntil(() => app.storage()["bip.emoji.skinTone"] === "4");
  await app.waitUntil(() => app.texts().includes("👍🏿"));

  await app.keyboard.press("escape");
  await app.waitUntil(() => app.value("id:emoji") === "");
  await app.keyboard.press("escape");
  await app.waitFor("id:palette");

  // Reopen Emoji picker and verify Dark tone persisted
  await app.press("Search Emoji");
  await app.waitFor("id:emoji:😀");
  await app.type("id:emoji", "thumbs up");
  await app.waitFor("id:emoji:👍");
  await app.waitUntil(() => app.texts().includes("👍🏿"));
  expect(app.texts()).toContain("Dark");

  // Keywords editor Cancel restores search focus cleanly
  await app.keyboard.press("mod+e");
  await app.waitFor("id:emoji-keywords");
  await app.press("id:emoji-cancel");
  await app.waitFor("id:emoji-editor", { state: "gone" });
  await app.keyboard.press("escape");
  await app.waitUntil(() => app.value("id:emoji") === "");
});
