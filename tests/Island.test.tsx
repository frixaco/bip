import { expect, open, test } from "nsh/test";

test("activity stays hidden until a sustained hover and hides again on exit", async () => {
  const app = await open("../App.tsx", {
    platform: "macos", clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { island: { enabled: true } }, bindings: [], sources: {} },
      "Bip.request": ({ method }: { method: string }) => {
        if (method === "island.context") return { hidden: false, haptics: false, playerFront: false, limitWarning: 80 };
        if (method === "island.list") return [{ id: "build", title: "Compiling", progress: 0.42, when: null, finished: false }];
        return [];
      },
      "Bip.widget": null, "Bip.search": [], "Bip.audio": { apps: [] },
    } },
  });
  await app.waitFor("id:island-open");
  const clock = app.clock!;
  expect(app.texts()).not.toContain("Compiling");
  await app.hover("id:island-open");
  await clock.runFor(150);
  await app.hover("Now Playing");
  await clock.runFor(300);
  expect(app.texts()).not.toContain("Compiling");
  await app.hover("id:island-open");
  await clock.runFor(260);
  expect(app.texts()).toContain("Compiling");
  await app.waitFor("id:island-content");
  await app.hover("Now Playing");
  await clock.runFor(210);
  expect(app.texts()).not.toContain("Compiling");
});
