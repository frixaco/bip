import { expect, open, test } from "nsh/test";
import { Bip } from "bip-native";
import { actions } from "../src/state/commands";
import {
  canonicalChord,
  claimedChords,
  hotkeyConflicts,
  isClaimedByGlobalHotkey,
  suppressConflictingActions,
} from "../src/state/hotkeys";
import { SAFARI_ROW, makeProfile, openApp } from "./helpers";

test("custom hotkeys rebind in Settings, focus Bip, toggle apps without flashing, and open Clipboard History with previews", async () => {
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
    host: {},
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
  await app.type("id:palette", "37 * 23");
  await app.waitFor("851");

  // 1. Settings shows the custom toggle shortcut and lets the user rebind it directly in place on the row.
  await app.keyboard.press("mod+,");
  await app.waitFor("⌘Space");
  await app.press("id:go-hotkeys");
  await app.waitFor("id:row-chord-bip.toggle");
  await app.press("id:row-chord-bip.toggle");
  await app.waitFor("id:row-chord-bip.toggle-capture");
  await app.host.send("hotkey-captured", "alt+space");
  await app.waitUntil(() => hotkeys["alt+space"] === "bip.toggle" && hotkeys["cmd+space"] === undefined);
  await app.press("id:settings-general");
  await app.waitFor("⌥Space");
  // 2. A covered palette is still open, even past the reopen timeout.
  await app.clock!.fastForward(45000);
  expect(app.window("settings").state()?.focused).toBe(true);
  await Bip.request({ method: "run", id: "bip.toggle" });
  await app.waitUntil(() => app.window("main").state()?.focused === true);
  expect(app.shows("851")).toBe(true);
  expect(app.window("settings").state()?.visible).toBe(true);
  await app.window("settings").pressClose();
  await app.press("id:palette-close");
  await app.waitUntil(() => app.window("main").state()?.visible === false);

  // 3. App hotkey toggles the app directly without opening the palette.
  const targetApp = Bip.search("").find(row => row.kind === "Application")!.id;
  await Bip.request({ method: "run", id: `app:${targetApp}` });
  await app.waitUntil(() => toggledApps.length === 1);
  expect(toggledApps).toEqual([targetApp]);
  expect(app.window("main").state()?.visible).toBe(false);

  // 4. Advance past the 30s reopen_within reset window, then fire clipboard.history:
  //    Clipboard History opens directly with its preview pane (no reset race).
  await app.clock!.fastForward(45000);
  await Bip.request({ method: "run", id: "clipboard.history" });
  await app.waitFor("id:history-preview");
  expect(app.window("main").state()?.visible).toBe(true);
  expect(app.texts()).toContain("Hello from clipboard preview");

  // 5. Repeated shortcuts leave the current view open.
  await Bip.request({ method: "run", id: "clipboard.history" });
  await Bip.request({ method: "run", id: "bip.toggle" });
  await app.clock!.fastForward(100);
  expect(app.window("main").state()?.visible).toBe(true);
  expect(app.shows("id:history-preview")).toBe(true);
});

test("hotkey registration conflicts are reported in Settings and Palette and structured via hotkeyConflicts()", async () => {
  const conflictMessage = "cmd+space: already in use by another app or system shortcut";
  const clipConflictMessage = "cmd+shift+c: already in use by another app or system shortcut";
  const structuredConflicts = [
    { action: "bip.toggle", chord: "cmd+space", reason: "already in use by another app or system shortcut" },
    { action: "clipboard.history", chord: "cmd+shift+c", reason: "already in use by another app or system shortcut" },
  ];

  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": {
          values: {
            hotkeys: {
              "cmd+space": "bip.toggle",
              "cmd+shift+c": "clipboard.history",
            },
          },
          sources: {},
          bindings: [conflictMessage, clipConflictMessage],
          hotkeyConflicts: structuredConflicts,
          shortcutError: conflictMessage,
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  // Palette toast surfaces the registration conflict.
  await app.waitFor("id:palette-toast");
  expect(app.texts()).toContain(conflictMessage);

  // Settings Hotkeys pane shows the conflict alert with both conflicting chords.
  await app.keyboard.press("mod+,");
  await app.press("id:go-hotkeys");
  await app.waitFor("id:hotkey-conflicts");
  const texts = app.texts();
  expect(texts).toContain("Shortcut registration conflict");
  expect(texts).toContain(conflictMessage);
  expect(texts).toContain(clipConflictMessage);

  // State helper exposes structured conflicts cleanly, deduplicates spelling variants, and parses legacy / raw messages.
  expect(hotkeyConflicts({
    hotkeyConflicts: [
      ...structuredConflicts,
      { action: "bip.toggle", chord: "Command+Space", reason: "already in use by another app or system shortcut" },
    ],
    bindings: [conflictMessage],
    shortcutError: conflictMessage,
  })).toEqual(structuredConflicts);

  expect(hotkeyConflicts({
    bindings: [clipConflictMessage, "Register hotkeys on the main thread"],
    shortcutError: conflictMessage,
    values: {
      hotkeys: {
        "cmd+space": "bip.toggle",
        "cmd+shift+c": "clipboard.history",
      },
    },
  })).toEqual([
    ...structuredConflicts,
    { action: "", chord: "", reason: "Register hotkeys on the main thread" },
  ]);
});

test("global [hotkeys] claims suppress colliding ⌘K action shortcuts while keeping the actions in the panel", () => {
  expect(canonicalChord("Command+Shift+KeyC")).toBe("shift+cmd+c");
  expect(canonicalChord("shift+mod+c")).toBe("shift+cmd+c");
  expect(canonicalChord("Opt + Mod + C")).toBe("alt+cmd+c");
  expect(canonicalChord("cmd+shift+comma")).toBe("shift+cmd+,");
  expect(canonicalChord("shift+mod+,")).toBe("shift+cmd+,");

  const globalHotkeys = {
    "cmd+space": "bip.toggle",
    "cmd+shift+c": "clipboard.history",
    "opt+cmd+c": "app:com.example.copytool",
    "cmd+shift+comma": "bip.settings",
    "alt+1": "app:com.superlogical.rex",
  };

  const claimed = claimedChords(globalHotkeys);
  expect(claimed.has("cmd+space")).toBe(true);
  expect(claimed.has("shift+cmd+c")).toBe(true);
  expect(claimed.has("alt+cmd+c")).toBe(true);
  expect(claimed.has("shift+cmd+,")).toBe(true);

  expect(isClaimedByGlobalHotkey("shift+mod+c", globalHotkeys)).toBe(true);
  expect(isClaimedByGlobalHotkey("alt+mod+c", globalHotkeys)).toBe(true);
  expect(isClaimedByGlobalHotkey("shift+mod+,", globalHotkeys)).toBe(true);
  expect(isClaimedByGlobalHotkey("mod+y", globalHotkeys)).toBe(false);
  expect(isClaimedByGlobalHotkey(undefined, globalHotkeys)).toBe(false);

  // Built-in action list: colliding shortcuts are cleared, unknown action IDs ignored, non-colliding shortcuts stay.
  const baseActions = [
    ...actions(["reveal", "open", "quick-look", "copy-file", "bundle", "path", "assign", "trash", "unknown-future-action"]),
  ];
  expect(baseActions.some(a => a.id === "unknown-future-action")).toBe(false);
  expect(baseActions.find(a => a.id === "copy-file")?.shortcut).toBe("shift+mod+c");
  expect(baseActions.find(a => a.id === "bundle")?.shortcut).toBe("shift+mod+c");

  const suppressed = suppressConflictingActions(baseActions, globalHotkeys);
  expect(suppressed.map(a => a.id)).toEqual(baseActions.map(a => a.id));

  // Claimed chords (shift+mod+c, alt+mod+c, shift+mod+,) have shortcuts suppressed.
  expect(suppressed.find(a => a.id === "copy-file")?.shortcut).toBeUndefined();
  expect(suppressed.find(a => a.id === "bundle")?.shortcut).toBeUndefined();
  expect(suppressed.find(a => a.id === "path")?.shortcut).toBeUndefined();
  expect(suppressed.find(a => a.id === "assign")?.shortcut).toBeUndefined();

  // Unclaimed chords (enter, mod+enter, mod+y, ctrl+x) stay intact.
  expect(suppressed.find(a => a.id === "reveal")?.shortcut).toBe("enter");
  expect(suppressed.find(a => a.id === "open")?.shortcut).toBe("mod+enter");
  expect(suppressed.find(a => a.id === "quick-look")?.shortcut).toBe("mod+y");
  expect(suppressed.find(a => a.id === "trash")?.shortcut).toBe("ctrl+x");

  // With empty [hotkeys], all action shortcuts remain untouched.
  const untouched = suppressConflictingActions(baseActions, {});
  expect(untouched.find(a => a.id === "copy-file")?.shortcut).toBe("shift+mod+c");
  expect(untouched.find(a => a.id === "path")?.shortcut).toBe("alt+mod+c");
});

test("rebindRow preserves previous hotkey when saving the new hotkey fails", async () => {
  const hotkeys: Record<string, string> = { "cmd+space": "bip.toggle" };
  const editAttempts: Array<{ section: string; key: string; value: unknown }> = [];

  const app = await openApp({
    host: {},
    bipNative: {
      "Bip.start": makeProfile({ values: { hotkeys: { ...hotkeys } } }),
      "Bip.search": [SAFARI_ROW],
      "Bip.request": () => [],
      "Bip.edit": (section: string, key: string, value: unknown) => {
        editAttempts.push({ section, key, value });
        if (section === "hotkeys" && key === "alt+space" && value === "bip.toggle") {
          throw new Error("Could not write config.toml");
        }
        if (section === "hotkeys") {
          if (value === null) delete hotkeys[key];
          else hotkeys[key] = String(value);
        }
        return makeProfile({ values: { hotkeys: { ...hotkeys } } });
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.press("id:go-hotkeys");
  await app.waitFor("id:row-chord-bip.toggle");

  // Record a new chord whose Bip.edit fails: cmd+space must NOT be deleted!
  await app.press("id:row-chord-bip.toggle");
  await app.waitFor("id:row-chord-bip.toggle-capture");
  await app.host.send("hotkey-captured", "alt+space");

  await app.waitUntil(() => editAttempts.length === 1);
  await app.waitUntil(() => app.texts().some(t => t.includes("Could not write config.toml")));
  expect(editAttempts).toEqual([{ section: "hotkeys", key: "alt+space", value: "bip.toggle" }]);
  expect(hotkeys).toEqual({ "cmd+space": "bip.toggle" });
});
