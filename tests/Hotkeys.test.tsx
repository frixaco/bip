import { expect, open, test } from "nsh/test";
import { Bip } from "bip-native";

test("custom hotkeys rebind in Settings, toggle Bip, toggle apps without flashing, and toggle Clipboard History with previews", async () => {
  const toggledApps: string[] = [];
  const hotkeys: Record<string, string> = {
    "cmd+space": "bip.toggle",
    "cmd+shift+c": "clipboard.history",
    "alt+1": "app:com.superlogical.rex",
    "alt+2": "cmd:helium-mcp",
  };
  const state = () => ({
    values: { launcher: { reopen_within: "30s" }, clipboard: { enabled: true }, hotkeys: { ...hotkeys } },
    sources: {},
    bindings: [],
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    clock: {},
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.edit": (section: string, key: string, value: string | null) => {
          if (section === "hotkeys") {
            if (value === null) delete hotkeys[key];
            else hotkeys[key] = value;
          }
          return state();
        },
        "Bip.toggleApp": (id: string) => { toggledApps.push(id); },
        "Bip.clipboard": (action: string) => {
          if (action === "status") {
            return { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 2048 };
          }
          if (action === "search") {
            return [{
              id: 1, kind: "text", name: "", preview: "Hello from clipboard preview",
              image: null, has_png: false, files: [], missing: false, pinned: false, copied_at: 1700000000,
            }];
          }
          return "";
        },
      },
    },
  });

  await app.waitFor("Suggestions");

  // 1. Settings shows the custom toggle shortcut (not a hardcoded prototype key) and lets the user rebind it.
  await app.keyboard.press("mod+,");
  await app.waitFor("⌘Space");
  await app.press("id:go-hotkeys");
  await app.waitFor("cmd+space");
  expect(app.texts()).not.toContain("Reserved for Bip Prototype");
  await app.press("id:edit-cmd+space");
  await app.clear("id:binding-key");
  await app.type("id:binding-key", "alt+space");
  await app.press("id:add-binding");
  await app.waitFor("alt+space");
  expect(hotkeys["cmd+space"]).toBeUndefined();
  expect(hotkeys["alt+space"]).toBe("bip.toggle");
  await app.press("id:settings-general");
  await app.waitFor("⌥Space");
  await app.press("id:settings-close");
  await app.waitFor("Suggestions");

  // 2. Real kernel hotkey event for bip.toggle hides the palette.
  await Bip.request({ method: "run", id: "bip.toggle" });
  await app.waitUntil(() => app.window("main").state()?.visible === false);

  // 3. App hotkey toggles the app directly without opening the palette.
  await Bip.request({ method: "run", id: "app:com.apple.finder" });
  await app.waitUntil(() => toggledApps.length === 1);
  expect(toggledApps).toEqual(["com.apple.finder"]);
  expect(app.window("main").state()?.visible).toBe(false);

  // 4. Advance past the 30s reopen_within reset window, then fire clipboard.history:
  //    Clipboard History opens directly with its preview pane (no reset race).
  await app.clock!.fastForward(45000);
  await Bip.request({ method: "run", id: "clipboard.history" });
  await app.waitFor("id:history-preview");
  expect(app.window("main").state()?.visible).toBe(true);
  expect(app.texts()).toContain("Hello from clipboard preview");

  // 5. Firing clipboard.history again toggles Clipboard History closed.
  await Bip.request({ method: "run", id: "clipboard.history" });
  await app.waitUntil(() => app.window("main").state()?.visible === false);

  // 6. Firing bip.toggle reopens the palette cleanly.
  await Bip.request({ method: "run", id: "bip.toggle" });
  await app.waitUntil(() => app.window("main").state()?.visible === true);
});
