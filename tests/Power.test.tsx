import { expect, open, test } from "nsh/test";

test("closed-lid setup waits for a click and offers a retry after refusal", async () => {
  const writes: boolean[] = [];
  let attempts = 0;
  const profile = (lid_closed: boolean) => ({ values: { keep_awake: { lid_closed } }, bindings: [], sources: {} });
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": profile(true),
      "Bip.request": ({ method }: { method: string }) => {
        if (method === "power.display" || method === "power.status") return null;
        expect(method).toBe("power.setup");
        if (++attempts === 1) throw Error("Permission declined");
        return { active: false, label: "Off", lidReady: true, withheld: false };
      },
      "Bip.edit": (section: string, key: string, value: boolean) => {
        expect([section, key]).toEqual(["keep_awake", "lid_closed"]);
        writes.push(value);
        return profile(value);
      },
    } },
  });
  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.press("id:settings-keep_awake");
  await app.waitFor("Set Up…");
  expect(attempts).toBe(0);
  await app.press("id:power-setup");
  await app.waitUntil(() => app.texts().some(t => t.includes("Permission declined")));
  await app.waitUntil(() => writes.length === 1);
  await app.press("id:power-setup");
  await app.waitFor("Applies to manual and automatic sessions.");
  expect(writes).toEqual([false, true]);
  expect(attempts).toBe(2);
  expect(app.texts()).not.toContain("Set Up…");
});
