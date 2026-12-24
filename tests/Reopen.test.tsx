import { expect, open, test } from "nsh/test";

test("when the global shortcut is taken, dismissing Bip still lets Finder reopen it", async () => {
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { values: {}, sources: {}, bindings: [], shortcutError: "Already registered" },
    } },
  });
  await app.waitFor("⌃⌥Space unavailable");
  await app.keyboard.press("escape");
  expect(app.quit()).toBe(false);
  expect(app.window("main").state()?.visible).toBe(false);
  await app.reopen();
  expect(app.window("main").state()?.visible).toBe(true);
  await app.type("id:palette", "2 + 2");
  await app.waitFor("4");
});
