import { expect, open, test } from "nsh/test";

test("missing media key access links straight to Settings without opening it automatically", async () => {
  const opened: string[] = [];
  const state = (enabled: boolean) => ({
    values: { island: { enabled: true, media_keys: enabled } }, sources: {}, bindings: [], needsAccessibility: enabled,
  });
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": state(false),
      "Bip.refresh": state(false),
      "Bip.request": () => ({ granted: false, settingsFront: false }),
      "Bip.edit": (group: string, key: string, enabled: boolean) => {
        expect([group, key]).toEqual(["island", "media_keys"]);
        return state(enabled);
      },
      "Bip.provider": (name: string) => { opened.push(name); },
    } },
  });
  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.press("id:settings-island");
  await app.waitFor("Volume and brightness keys");
  expect(app.texts()).not.toContain("Open Settings");
  await app.press("id:media-keys");
  await app.waitFor("Open Settings");
  expect(opened).toEqual([]);
  await app.press("id:media-access");
  expect(opened).toEqual(["accessibility"]);
  await app.press("id:media-keys");
  await app.waitUntil(() => !app.texts().includes("Open Settings"));
});

test("Bip can reveal its own bundle and notices a grant without another click", async () => {
  const opened: string[] = [];
  let allowed = false;
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { values: {}, bindings: [], sources: {} },
      "Bip.request": ({method}: {method:string}) => method === "accessibility.status"
        ? { granted: allowed, settingsFront: true } : null,
      "Bip.provider": (name: string) => { opened.push(name); },
    } },
  });
  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.press("id:settings-switcher");
  await app.waitFor("Open Settings");
  expect(opened).toEqual([]);
  await app.press("id:reveal-bip");
  expect(opened).toEqual(["reveal-bip"]);
  await app.press("id:ax");
  expect(app.texts()).not.toContain("Allowed");
  allowed = true;
  await app.waitFor("Allowed");
  expect(opened).toEqual(["reveal-bip", "accessibility"]);
  expect(app.texts()).not.toContain("Open Settings");
});

test("switcher leaves unfiltered icons to macOS and requests pictures only on click", async () => {
  const opened: string[] = [];
  const switcher: Record<string, boolean | string> = {};
  const state = () => ({ values: { switcher: { ...switcher } }, bindings: [], sources: {}, screenAccess: false });
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": state(), "Bip.refresh": state,
      "Bip.request": () => ({ granted: true, settingsFront: false }),
      "Bip.edit": (group: string, key: string, value: boolean | string) => {
        expect(group).toBe("switcher");
        switcher[key] = value;
        return state();
      },
      "Bip.provider": (name: string) => { opened.push(name); },
    } },
  });
  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.press("id:settings-switcher");
  await app.waitFor("macOS handles ⌘Tab.");
  await app.press("id:switcher-enabled");
  await app.waitFor("Allow Previews");
  expect(opened).toEqual([]);
  await app.press("id:switcher-recording");
  expect(opened).toEqual(["screen-recording"]);
  await app.press("id:switcher-pictures");
  await app.waitUntil(() => !app.texts().includes("Allow Previews"));
  await app.press("id:switcher-hide-none");
  await app.waitFor("macOS handles ⌘Tab.");
  expect(switcher).toEqual({enabled:true, window_pictures:false, hide_apps_without_windows:"none"});
  await app.press("id:switcher-hide-finder");
  await app.waitFor("Bip steps in only when Finder has no windows.");
});

test("a media key conflict can be rechecked without a permission prompt or changing the switch", async () => {
  const state = { values: { island: { enabled: true, media_keys: true } }, sources: {}, bindings: [] };
  const reason = "Paused while Vorssaint is running.";
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { ...state, mediaKeyError: reason },
      "Bip.refresh": (why: string) => { expect(why).toBe("accessibility"); return state; },
    } },
  });
  await app.waitFor("Suggestions");
  expect(app.texts()).not.toContain(reason);
  await app.keyboard.press("mod+,");
  await app.press("id:settings-island");
  await app.waitFor(reason);
  expect(app.texts()).not.toContain("Open Settings");
  await app.press("id:media-retry");
  await app.waitFor("Show levels when the island is visible.");
  expect(app.texts()).not.toContain(reason);
});
