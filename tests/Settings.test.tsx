import { expect, open, test } from "nsh/test";
import { formatChordParts, keyEventToChord, normalizeChord } from "../src/settings/Bindings";

test("chord helpers normalize, format keycaps, and convert hardware key events cleanly", () => {
  expect(normalizeChord("Command + Shift + C")).toBe("shift+cmd+c");
  expect(normalizeChord("Command+Shift+KeyC")).toBe("shift+cmd+c");
  expect(normalizeChord("opt+1")).toBe("alt+1");
  expect(normalizeChord("opt+return")).toBe("alt+enter");
  expect(normalizeChord("cmd+plus")).toBe("cmd+=");
  expect(formatChordParts("cmd+space")).toEqual(["⌘", "Space"]);
  expect(formatChordParts("cmd+shift+c")).toEqual(["⇧", "⌘", "C"]);
  expect(formatChordParts("alt+2")).toEqual(["⌥", "2"]);
  expect(formatChordParts("cmd+enter")).toEqual(["⌘", "↵"]);
  expect(formatChordParts("cmd+up")).toEqual(["⌘", "↑"]);

  const baseEvent = {
    key: "",
    code: "",
    modifiers: { control: false, alt: false, shift: false, platform: false, altGraph: false },
    repeat: false,
    defaultPrevented: false,
    timestamp: 0,
    cancelled: false,
    isComposing: false,
  };

  expect(keyEventToChord({ ...baseEvent, key: "Escape", code: "Escape" })).toEqual({ cancelled: true });
  expect(keyEventToChord({ ...baseEvent, key: "Backspace", code: "Backspace" })).toEqual({ cleared: true });
  expect(keyEventToChord({ ...baseEvent, key: "Meta", code: "MetaLeft", modifiers: { ...baseEvent.modifiers, platform: true } })).toEqual({});
  expect(keyEventToChord({ ...baseEvent, key: "Shift", code: "ShiftLeft", modifiers: { ...baseEvent.modifiers, shift: true } })).toEqual({});
  expect(keyEventToChord({ ...baseEvent, key: "k", code: "KeyK" }).error).toContain("Include a modifier key");
  expect(
    keyEventToChord({
      ...baseEvent,
      key: "K",
      code: "KeyK",
      modifiers: { ...baseEvent.modifiers, shift: true },
    }).error,
  ).toContain("Include a modifier key");
  expect(
    keyEventToChord({
      ...baseEvent,
      key: "Tab",
      code: "Tab",
      modifiers: { ...baseEvent.modifiers, platform: true },
    }).error,
  ).toContain("reserved for the App Switcher");
  expect(
    keyEventToChord({
      ...baseEvent,
      key: "Tab",
      code: "Tab",
      modifiers: { ...baseEvent.modifiers, platform: true, shift: true },
    }).error,
  ).toContain("reserved for the App Switcher");
  expect(
    keyEventToChord({
      ...baseEvent,
      key: " ",
      code: "Space",
      modifiers: { ...baseEvent.modifiers, platform: true },
    }),
  ).toEqual({ chord: "cmd+space" });
  expect(
    keyEventToChord({
      ...baseEvent,
      key: "C",
      code: "KeyC",
      modifiers: { ...baseEvent.modifiers, platform: true, shift: true },
    }),
  ).toEqual({ chord: "shift+cmd+c" });
  expect(
    keyEventToChord({
      ...baseEvent,
      key: "Enter",
      code: "Enter",
      modifiers: { ...baseEvent.modifiers, alt: true },
    }),
  ).toEqual({ chord: "alt+enter" });
  expect(
    keyEventToChord({
      ...baseEvent,
      key: "ArrowUp",
      code: "ArrowUp",
      modifiers: { ...baseEvent.modifiers, control: true, platform: true },
    }),
  ).toEqual({ chord: "ctrl+cmd+up" });
  expect(
    keyEventToChord({
      ...baseEvent,
      key: ",",
      code: "Comma",
      modifiers: { ...baseEvent.modifiers, platform: true },
    }),
  ).toEqual({ chord: "cmd+," });
  expect(
    keyEventToChord({
      ...baseEvent,
      key: "Backspace",
      code: "",
      modifiers: { ...baseEvent.modifiers, platform: true },
    }),
  ).toEqual({ chord: "cmd+backspace" });
  expect(keyEventToChord({ ...baseEvent, key: "F13", code: "F13" })).toEqual({ chord: "f13" });
});

test("V5 Settings shell shows monochrome sidebar, gear tooltips without inline TOML pills, and clean Keep Awake session header", async () => {
  let powerState: {
    active: boolean;
    paused: boolean;
    source: string;
    remaining: number | null;
    label: string;
    lid: boolean;
    lidReady: boolean;
    withheld: boolean;
    accessibility: boolean;
  } = {
    active: true,
    paused: false,
    source: "On power",
    remaining: null,
    label: "On power",
    lid: true,
    lidReady: true,
    withheld: false,
    accessibility: true,
  };

  const state = () => ({
    values: {
      hotkeys: { "cmd+space": "bip.toggle" },
      launcher: { reopen_within: "30s" },
      keep_awake: { lid_closed: true, display_may_sleep: true },
    },
    sources: {
      "launcher.reopen_within": "config.toml",
      "keep_awake.lid_closed": "hosts/studio.toml",
    },
    bindings: [],
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    clock: {},
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.request": ({ method }: { method: string }) => {
          if (method === "power.status") return powerState;
          if (method === "power.display") return null;
          if (method === "power.start") {
            powerState = {
              ...powerState,
              source: "Manual",
              remaining: 6120,
              label: "1h 42m",
            };
            return powerState;
          }
          return null;
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.waitFor("id:settings-sidebar");

  // No ~/.config/bip/ sidebar box, no inline config.toml text pills, no static count badge.
  expect(app.shows("id:config-folder")).toBe(false);
  expect(app.texts().some(t => t.includes("config.toml") || t.includes("~/.config/bip"))).toBe(false);

  // Header ConfigGear reveals tooltip on hover.
  expect(app.accessibility("id:settings-config-gear")?.label).toBe("Can be configured in ~/.config/bip/config.toml");
  await app.hover("id:settings-config-gear");
  await app.clock!.runFor(300);
  await app.waitFor("Can be configured in ~/.config/bip/config.toml");

  // Keep Awake pane: host-specific gear on Closed-Lid toggle, clean indefinite session header (no contradictory countdown or jargon).
  await app.press("id:settings-keep_awake");
  await app.waitFor("id:power-session-heading");
  expect(app.texts()).toContain("Session active");
  expect(app.texts()).toContain("On power");
  expect(app.texts().some(t => t.includes("Hot Guard") || t === "Ready")).toBe(false);
  expect(app.texts().some(t => t.includes("hosts/studio.toml"))).toBe(false);
  expect(app.accessibility("id:config-gear--config-bip-hosts-studio-toml")?.label)
    .toBe("Can be configured in ~/.config/bip/hosts/studio.toml");

  // Switching to a timed session displays the remaining countdown cleanly.
  await app.press("id:power-start-2h");
  await app.waitFor("1h 42m");
  expect(app.texts()).toContain("Session active");
});

test("interactive chord recorder captures shortcuts, cancels on Escape without closing Settings, and displays backend conflicts", async () => {
  const hotkeys: Record<string, string> = {
    "cmd+space": "bip.toggle",
  };
  const state = () => ({
    values: { hotkeys: { ...hotkeys } },
    sources: {},
    bindings: ["Could not register cmd+shift+c: already in use by another app"],
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.edit": (group: string, key: string, value: string | null) => {
          if (group === "hotkeys") {
            if (value === null) delete hotkeys[key];
            else hotkeys[key] = value;
          }
          return state();
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.press("id:settings-hotkeys");
  await app.waitFor("id:hotkey-conflicts");
  expect(app.texts()).toContain("Could not register cmd+shift+c: already in use by another app");

  // Start recording and cancel with Escape: Settings window must stay open.
  await app.press("id:record-shortcut");
  await app.waitFor("id:record-shortcut-capture");
  await app.keyboard.press("escape");
  await app.waitFor("id:record-shortcut");
  expect(app.windowIds()).toContain("settings");

  // Record a chord via hardware key events and save it.
  await app.press("id:record-shortcut");
  await app.waitFor("id:record-shortcut-capture");
  await app.keyboard.press("mod+shift+k");
  await app.waitFor("id:record-shortcut-clear");
  await app.clear("id:binding-target");
  await app.type("id:binding-target", "clipboard.history");
  await app.press("id:add-binding");
  await app.waitFor("shift+cmd+k");
  expect(hotkeys["shift+cmd+k"]).toBe("clipboard.history");

  // Clear button resets an unsaved recorded chord cleanly.
  await app.press("id:record-shortcut");
  await app.waitFor("id:record-shortcut-capture");
  await app.keyboard.press("alt+1");
  await app.waitFor("id:record-shortcut-clear");
  await app.press("id:record-shortcut-clear");
  await app.waitUntil(() => !app.shows("id:record-shortcut-clear"));
});

test("first-run toggle-hotkey onboarding opens Keyboard Shortcuts and binds ⌘Space or custom chord", async () => {
  const hotkeys: Record<string, string> = {};
  const performed: string[] = [];
  const state = () => ({
    values: { hotkeys: { ...hotkeys } },
    sources: {},
    bindings: [],
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.find": (id: string) =>
          id === "com.apple.Keyboard-Settings.extension"
            ? {
                id,
                label: "Keyboard",
                kind: "System Settings",
                group: "Results",
                actions: ["open", "name"],
                target: "x-apple.systempreferences:com.apple.Keyboard-Settings.extension",
                keywords: null,
                icon: null,
              }
            : null,
        "Bip.perform": (id: string, _q: string, action: string) => {
          performed.push(`${id}:${action}`);
          return null;
        },
        "Bip.edit": (group: string, key: string, value: string | null) => {
          if (group === "hotkeys") {
            if (value === null) delete hotkeys[key];
            else hotkeys[key] = value;
          }
          return state();
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.waitFor("id:toggle-onboarding");

  // Direct link to Keyboard Shortcuts opens the Keyboard Settings pane.
  await app.press("id:onboarding-keyboard-settings");
  await app.waitUntil(() => performed.length === 1);
  expect(performed).toEqual(["com.apple.Keyboard-Settings.extension:open"]);

  // Clicking "Use ⌘Space" saves bip.toggle and dismisses the onboarding card.
  await app.press("id:onboarding-use-cmd-space");
  await app.waitUntil(() => !app.shows("id:toggle-onboarding"));
  expect(hotkeys["cmd+space"]).toBe("bip.toggle");
  await app.waitFor("⌘Space");
});

test("Surfaces island module toggles/order and Mixer Discord/Teams opt-in persist cleanly", async () => {
  const edits: Array<{ group: string; key: string; value: unknown }> = [];
  const island: Record<string, unknown> = {
    enabled: true,
    show_awake: true,
    show_ai_limits: true,
    show_servers: true,
    show_shelf: true,
    show_media_hud: true,
    modules: ["ai_limits", "servers", "shelf"],
  };
  let allowExcluded: string[] = [];

  const state = () => ({
    values: {
      hotkeys: { "cmd+space": "bip.toggle" },
      island: { ...island },
      mixer: { allow_excluded: [...allowExcluded] },
      switcher: { enabled: true, window_pictures: true, hide_apps_without_windows: "all" },
    },
    sources: {},
    bindings: [],
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.request": () => ({ granted: true, settingsFront: false }),
        "Bip.edit": (group: string, key: string, value: unknown) => {
          edits.push({ group, key, value });
          if (group === "island") island[key] = value;
          if (group === "mixer" && key === "allow_excluded" && Array.isArray(value)) {
            allowExcluded = value as string[];
          }
          return state();
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");

  // Mixer Discord & Teams opt-in toggles in General.
  await app.waitFor("id:mixer-allow-discord");
  await app.press("id:mixer-allow-discord");
  await app.waitUntil(() => allowExcluded.includes("com.hnc.Discord"));
  await app.press("id:mixer-allow-teams");
  await app.waitUntil(() => allowExcluded.includes("com.microsoft.teams2"));
  await app.press("id:mixer-allow-discord");
  await app.waitUntil(() => !allowExcluded.includes("com.hnc.Discord") && allowExcluded.includes("com.microsoft.teams2"));

  // Dynamic Island per-module visibility & ordering in Surfaces.
  await app.press("id:settings-island");
  await app.waitFor("id:island-show-awake");
  await app.press("id:island-show-awake");
  await app.press("id:island-show-ai-limits");
  await app.press("id:island-show-servers");
  await app.press("id:island-show-shelf");
  await app.press("id:island-show-media-hud");
  await app.waitUntil(() =>
    island.show_awake === false
    && island.show_ai_limits === false
    && island.show_servers === false
    && island.show_shelf === false
    && island.show_media_hud === false,
  );

  await app.press("id:island-module-down-ai_limits");
  await app.waitUntil(() => JSON.stringify(island.modules) === JSON.stringify(["servers", "ai_limits", "shelf"]));

  // Switcher pane has zero H/Q shortcut claims.
  await app.press("id:settings-switcher");
  await app.waitFor("id:switcher-enabled");
  expect(app.texts().some(t => /\bH\b.*\bQ\b|Press H to hide|Press Q to quit/i.test(t))).toBe(false);
});

test("Settings search filters and navigates panes, persists updates.mode, resets recording on tab switch, and normalizes island modules", async () => {
  let updatesMode = "ask";
  let islandModules: string[] = ["shelf", "shelf"];
  let powerState = {
    active: true,
    paused: true,
    source: "Manual",
    remaining: null as number | null,
    label: "Paused",
    lid: false,
    lidReady: true,
    withheld: false,
    accessibility: true,
  };

  const state = () => ({
    values: {
      hotkeys: {},
      updates: { mode: updatesMode },
      island: { enabled: true, modules: [...islandModules] },
      keep_awake: { lid_closed: true, display_may_sleep: true },
    },
    sources: {},
    bindings: [],
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.request": ({ method }: { method: string }) => {
          if (method === "power.status") return powerState;
          if (method === "power.display") return null;
          if (method === "accessibility.status") return { granted: true, settingsFront: false };
          return null;
        },
        "Bip.edit": (group: string, key: string, value: unknown) => {
          if (group === "updates" && key === "mode" && typeof value === "string") updatesMode = value;
          if (group === "island" && key === "modules" && Array.isArray(value)) islandModules = value as string[];
          return state();
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.waitFor("id:settings-search");

  // Search filter navigates cleanly for every key settings keyword and shows empty state on miss.
  for (const [query, expectedPaneId] of [
    ["lid", "id:power-session-heading"],
    ["island", "id:enable-island"],
    ["switcher", "id:switcher-enabled"],
    ["hotkey", "id:record-shortcut"],
    ["update", "id:updates-mode-install"],
    ["discord", "id:mixer-allow-discord"],
  ] as const) {
    await app.clear("id:settings-search");
    await app.type("id:settings-search", query);
    await app.waitFor(expectedPaneId);
  }

  await app.clear("id:settings-search");
  await app.type("id:settings-search", "zzznomatch");
  await app.waitFor("id:settings-search-empty");
  await app.clear("id:settings-search");

  // General pane: [updates].mode persists install / off / ask cleanly.
  await app.press("id:settings-general");
  await app.waitFor("id:updates-mode-install");
  await app.press("id:updates-mode-install");
  await app.waitUntil(() => updatesMode === "install");
  await app.press("id:updates-mode-off");
  await app.waitUntil(() => updatesMode === "off");

  // Keep Awake paused header shows "Session paused" without duplicate "Paused" suffix.
  await app.press("id:settings-keep_awake");
  await app.waitFor("id:power-session-heading");
  expect(app.texts()).toContain("Session paused");
  expect(app.texts()).not.toContain("Paused");
  expect(app.shows("id:power-session-duration")).toBe(false);

  // Island module order normalizes duplicate/partial configs and enforces move bounds.
  await app.press("id:settings-island");
  await app.waitFor("id:island-module-up-shelf");
  expect(app.shows("id:island-module-up-ai_limits")).toBe(true);
  expect(app.shows("id:island-module-down-servers")).toBe(true);
  await app.press("id:island-module-down-shelf");
  await app.waitUntil(() => JSON.stringify(islandModules) === JSON.stringify(["ai_limits", "shelf", "servers"]));

  // Switching directly between two ChordRecorders keeps recording active, and switching tabs resets it so Esc closes Settings.
  await app.press("id:settings-hotkeys");
  await app.waitFor("id:onboarding-record");
  await app.press("id:onboarding-record");
  await app.waitFor("id:onboarding-record-capture");
  await app.press("id:record-shortcut");
  await app.waitFor("id:record-shortcut-capture");
  await app.press("id:settings-general");
  await app.waitFor("id:updates-mode-install");
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.window("settings").state()?.visible);
});
