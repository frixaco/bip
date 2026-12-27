import { expect, open, test } from "nsh/test";
import { encodeFileQuicklink, formatChordParts, keyEventToChord, normalizeChord } from "../src/settings/Bindings";
import { parseUnplugDelaySeconds } from "../src/settings/KeepAwake";
import { formatShortcutHint } from "../src/ui/Controls";
import { suppressConflictingActions } from "../src/state/hotkeys";
import { actions } from "../src/state/commands";
import { profile, type GuestExtension } from "../src/state/profile";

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

test("Settings shell shows monochrome sidebar, gear tooltips without inline TOML pills, and clean Keep Awake session header", async () => {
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

test("interactive chord recorder captures shortcuts, cancels on Escape without closing Settings, creates custom commands, and displays backend conflicts", async () => {
  const hotkeys: Record<string, string> = {
    "cmd+space": "bip.toggle",
  };
  const aliases: Record<string, string> = {};
  let scripts: Array<{
    id: string;
    slug: string;
    title: string;
    icon: string | null;
    command: string;
    mode: string;
    cwd: string | null;
    arguments: string[];
    showInSearch: boolean;
  }> = [];
  const state = () => ({
    values: { hotkeys: { ...hotkeys }, aliases: { ...aliases } },
    sources: {},
    bindings: ["Could not register cmd+shift+c: already in use by another app"],
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    host: {},
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.refresh": () => state(),
        "Bip.request": (req: Record<string, unknown>) => {
          if (req.method === "commands.list") return scripts;
          if (req.method === "commands.targets") {
            return [
              { id: "bip.toggle", label: "Toggle Bip Launcher", kind: "Command" },
              { id: "clipboard.history", label: "Clipboard History", kind: "Command" },
              ...scripts.map(s => ({ id: s.id, label: s.title, kind: "Script", icon: s.icon })),
            ];
          }
          if (req.method === "commands.save") {
            const title = String(req.title ?? "");
            const slug = String(req.slug || title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, ""));
            const next = {
              id: `cmd:${slug}`,
              slug,
              title,
              icon: (req.icon as string | null) ?? "terminal",
              command: String(req.command ?? ""),
              mode: String(req.mode ?? "silent"),
              cwd: (req.cwd as string | null) ?? null,
              arguments: Array.isArray(req.arguments) ? (req.arguments as string[]) : [],
              showInSearch: req.showInSearch !== false,
            };
            scripts = [...scripts.filter(s => s.slug !== slug), next];
            return next;
          }
          if (req.method === "commands.delete") {
            const slug = String(req.slug ?? "");
            scripts = scripts.filter(s => s.slug !== slug);
            for (const [k, v] of Object.entries(hotkeys)) {
              if (v === `cmd:${slug}`) delete hotkeys[k];
            }
            return null;
          }
          return null;
        },
        "Bip.edit": (group: string, key: string, value: string | null) => {
          if (group === "hotkeys") {
            if (value === null) delete hotkeys[key];
            else hotkeys[key] = value;
          }
          if (group === "aliases") {
            if (value === null) delete aliases[key];
            else aliases[key] = value;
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

  // Open + Shortcut picker, start recording and cancel with Escape: Settings window must stay open.
  await app.press("id:hotkeys-new-shortcut");
  await app.waitFor("id:record-shortcut");
  await app.press("id:record-shortcut");
  await app.waitFor("id:record-shortcut-capture");
  await app.keyboard.press("escape");
  await app.waitFor("id:record-shortcut");
  expect(app.windowIds()).toContain("settings");

  // Clear button resets an unsaved recorded chord cleanly.
  await app.press("id:record-shortcut");
  await app.waitFor("id:record-shortcut-capture");
  await app.host.send("hotkey-captured", "alt+1");
  await app.waitFor("id:record-shortcut-clear");
  await app.press("id:record-shortcut-clear");
  await app.waitUntil(() => !app.shows("id:record-shortcut-clear"));
  await app.press("id:shortcut-picker-close");

  // Create a custom shell command with hotkey + alias in one seamless flow via + Command.
  await app.press("id:hotkeys-new-command");
  await app.waitFor("id:command-editor");
  await app.type("id:command-name", "Helium (MCP)");
  await app.type("id:command-body", 'open -a "Helium" --args --remote-debugging-port=9222');
  await app.press("id:command-hotkey");
  await app.waitFor("id:command-hotkey-capture");
  await app.host.send("hotkey-captured", "alt+2");
  await app.type("id:command-alias", "hmcp");
  await app.press("id:command-save");

  await app.waitFor("id:hotkey-row-cmd:helium-mcp");
  expect(hotkeys["alt+2"]).toBe("cmd:helium-mcp");
  expect(aliases["cmd:helium-mcp"]).toBe("hmcp");
  expect(app.texts()).toContain("Helium (MCP)");

  // Delete the custom command cleanly with confirmation.
  await app.press("id:delete-command-helium-mcp");
  await app.waitFor("id:delete-command-confirm");
  await app.press("id:delete-command-confirm");
  await app.waitUntil(() => !app.shows("id:hotkey-row-cmd:helium-mcp"));
  expect(hotkeys["alt+2"]).toBeUndefined();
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
    host: {},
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

const MOCK_EXTENSIONS = [
  {
    name: "ai-usage",
    title: "AI Usage",
    version: "1.0.0",
    bundled: true,
    installed: true,
    source: "bundled",
    canUpdate: false,
    enabled: true,
    approved: true,
    commands: [{ id: "ext:ai-usage/show", title: "AI Usage", action: false }],
    search: false,
    background: [180],
    launcher: ["ai-usage/limits"],
    island: ["ai-usage/limits"],
    widgets: [
      {
        id: "ai-usage/limits",
        title: "AI Limits",
        surfaces: ["launcher", "island"],
        launcherSpan: 8,
        islandSize: "half",
      },
    ],
    settings: [
      {
        key: "limit_warning",
        title: "Low quota threshold (%)",
        kind: "choice",
        options: ["10", "20", "30"],
        defaultValue: "20",
        value: "20",
        hasSecret: false,
      },
      {
        key: "claude_api_key",
        title: "Claude API Key",
        kind: "secret",
        options: [],
        placeholder: "sk-ant-…",
        defaultValue: null,
        value: null,
        hasSecret: true,
      },
    ],
    permissions: [],
    error: null,
    running: true,
    activeViews: 1,
    lastUsedMs: null,
    calls: 12,
    heapLimitMb: 256,
    logs: ["[ai-usage] refreshed"],
  },
  {
    name: "amp",
    title: "Amp",
    version: "1.0.0",
    bundled: true,
    installed: true,
    source: "bundled",
    canUpdate: false,
    enabled: true,
    approved: true,
    commands: [{ id: "ext:amp/show", title: "Amp Threads", action: false }],
    search: false,
    background: [15],
    launcher: ["amp/threads"],
    island: ["amp/threads"],
    widgets: [
      {
        id: "amp/threads",
        title: "Amp Threads",
        surfaces: ["launcher", "island"],
        launcherSpan: 6,
        islandSize: "half",
      },
    ],
    settings: [],
    permissions: [],
    error: null,
    running: true,
    activeViews: 0,
    lastUsedMs: null,
    calls: 0,
    heapLimitMb: 256,
    logs: [],
  },
];

test("Surfaces unified island tiles/indicators, Widgets extension list, and Mixer Discord/Teams opt-in persist cleanly", async () => {
  const edits: Array<{ group: string; key: string; value: unknown }> = [];
  const island: Record<string, unknown> = {
    enabled: true,
    show_awake: true,
    show_servers: true,
    show_shelf: true,
    show_media_hud: true,
    modules: ["ai-usage/limits", "servers", "shelf"],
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
    host: {},
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Extensions.list": () => MOCK_EXTENSIONS,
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

  // Dynamic Island Indicators & unified Tiles UI in Surfaces.
  await app.press("id:settings-island");
  await app.waitFor("id:island-show-awake");
  await app.waitFor("id:island-tile-toggle-ai-usage/limits");

  // Legacy hardcoded toggles ("Amp threads", "Agent sounds", "AI limits tile") are gone.
  const islandTexts = app.texts();
  expect(islandTexts).not.toContain("Amp threads");
  expect(islandTexts).not.toContain("Agent sounds");
  expect(islandTexts).not.toContain("AI limits tile");
  expect(app.shows("id:island-show-ai-limits")).toBe(false);

  // Indicators: Keep Awake pill & Volume and brightness HUD toggle cleanly.
  await app.press("id:island-show-awake");
  await app.press("id:island-show-media-hud");
  await app.waitUntil(() => island.show_awake === false && island.show_media_hud === false);

  // Unified tile reordering writes cleanly to island.modules.
  await app.press("id:island-tile-down-ai-usage/limits");
  await app.waitUntil(() =>
    JSON.stringify(island.modules) === JSON.stringify(["servers", "ai-usage/limits", "shelf"]),
  );
  await app.press("id:island-tile-up-shelf");
  await app.waitUntil(() =>
    JSON.stringify(island.modules) === JSON.stringify(["servers", "shelf", "ai-usage/limits"]),
  );

  // Toggling an inactive extension tile ON appends it to island.modules.
  await app.press("id:island-tile-toggle-amp/threads");
  await app.waitUntil(() =>
    JSON.stringify(island.modules) === JSON.stringify(["servers", "shelf", "ai-usage/limits", "amp/threads"]),
  );

  // Toggling active tiles OFF removes them from island.modules and persists built-in flags.
  await app.press("id:island-tile-toggle-ai-usage/limits");
  await app.press("id:island-tile-toggle-servers");
  await app.press("id:island-tile-toggle-shelf");
  await app.waitUntil(() =>
    island.show_servers === false
    && island.show_shelf === false
    && JSON.stringify(island.modules) === JSON.stringify(["amp/threads"]),
  );

  // Widgets Settings removes legacy Music/presets/Swap cards/Available Widgets labels and exposes spatial grid + clean toggles.
  await app.press("id:settings-widgets");
  await app.waitFor("id:widgets-stage");
  await app.waitFor("id:card-ai-usage/limits");
  expect(app.shows("id:usage")).toBe(false);
  expect(app.shows("id:card-now-playing")).toBe(false);
  expect(app.shows("id:swap")).toBe(false);
  expect(app.shows("id:layout-Default")).toBe(false);
  expect(app.shows("id:widget-resize-ai-usage/limits")).toBe(true);
  expect(app.texts()).not.toContain("Now Playing");
  expect(app.texts()).not.toContain("Available Widgets");
  expect(app.texts()).not.toContain("Swap cards");
  expect(app.texts()).not.toContain("Read AI limits");
  expect(app.shows("id:card-amp/threads")).toBe(true);

  // Dragging the right-edge resize sash dynamically resizes AI Limits and persists launcher.widgets.
  await app.drag("id:widget-resize-ai-usage/limits", { x: -110, y: 0 });
  await app.waitUntil(() =>
    edits.some(e => e.group === "launcher" && e.key === "widgets" && JSON.stringify(e.value) !== JSON.stringify([["ai-usage/limits:8", "keep-awake:4"]])),
  );

  // Switcher pane has zero H/Q shortcut claims.
  await app.press("id:settings-switcher");
  await app.waitFor("id:switcher-enabled");
  expect(app.texts().some(t => /\bH\b.*\bQ\b|Press H to hide|Press Q to quit/i.test(t))).toBe(false);
});

test("Settings Extensions tab shows version, running/idle status, update, delete, inline settings, and bundled install cleanly", async () => {
  let rows: GuestExtension[] = [
    { ...MOCK_EXTENSIONS[0] },
    {
      name: "linear",
      title: "Linear Issues",
      version: "0.4.2",
      bundled: false,
      installed: true,
      source: "git",
      canUpdate: true,
      enabled: true,
      approved: true,
      commands: [{ id: "ext:linear/list", title: "My Issues", action: false }],
      search: false,
      background: [],
      launcher: ["linear/issues"],
      island: [],
      widgets: [],
      settings: [],
      permissions: [],
      error: null,
      running: false,
      activeViews: 0,
      lastUsedMs: null,
      calls: 0,
      heapLimitMb: 256,
      logs: [],
    },
    {
      ...MOCK_EXTENSIONS[1],
      installed: false,
      enabled: false,
      running: false,
    },
  ];
  const actions: string[] = [];

  const app = await open("../App.tsx", {
    platform: "macos",
    host: {},
    modules: {
      "bip-native": {
        "Bip.start": { values: { hotkeys: { "cmd+space": "bip.toggle" } }, sources: {}, bindings: [] },
        "Bip.refresh": () => ({ values: { hotkeys: { "cmd+space": "bip.toggle" } }, sources: {}, bindings: [] }),
        "Extensions.list": () => rows.map(r => ({ ...r })),
        "Extensions.setEnabled": (name: string, enabled: boolean) => {
          actions.push(`enable:${name}:${enabled}`);
          rows = rows.map(r => r.name === name ? { ...r, enabled } : r);
        },
        "Extensions.update": (name: string) => {
          actions.push(`update:${name}`);
          rows = rows.map(r => r.name === name ? { ...r, version: "0.5.0", canUpdate: false } : r);
        },
        "Extensions.remove": (name: string) => {
          actions.push(`remove:${name}`);
          rows = rows.filter(r => r.name !== name);
        },
        "Extensions.install": (source: string) => {
          actions.push(`install:${source}`);
          if (source === "bundled:amp") {
            rows = rows.map(r => r.name === "amp" ? { ...r, installed: true, enabled: true, running: true } : r);
          }
        },
        "Extensions.verify": (target: string) => {
          actions.push(`verify:${target}`);
          return { ok: true, name: target, title: "AI Usage", permissions: [], entries: 3, error: null };
        },
        "Extensions.setSetting": (name: string, key: string, value: unknown) => {
          actions.push(`setting:${name}:${key}:${String(value)}`);
          rows = rows.map(r => r.name === name
            ? { ...r, settings: (r.settings ?? []).map(s => s.key === key ? { ...s, value } : s) }
            : r);
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.press("id:settings-extensions");
  await app.waitFor("id:settings-extensions-installed");

  // Clean scannable rows with version, running/idle state, and zero useless section headings.
  expect(app.texts()).toContain("v1.0.0");
  expect(app.texts()).toContain("v0.4.2");
  expect(app.texts()).toContain("Running");
  expect(app.texts()).toContain("Idle");
  expect(app.texts()).not.toContain("Available Built-in");

  // Expand AI Usage inline settings drawer, change choice setting, and run Verify.
  await app.press("id:settings-ext-expand-ai-usage");
  await app.waitFor("id:settings-ext-drawer-ai-usage");
  await app.press("id:settings-ext-setting-ai-usage-limit_warning-30");
  await app.waitUntil(() => actions.includes("setting:ai-usage:limit_warning:30"));
  await app.press("id:settings-ext-verify-ai-usage");
  await app.waitFor("id:settings-ext-verify-result-ai-usage");

  // Update & Delete removable Git extension cleanly.
  await app.press("id:settings-ext-update-linear");
  await app.waitUntil(() => actions.includes("update:linear"));
  await app.waitFor("v0.5.0");
  await app.press("id:settings-ext-delete-linear");
  await app.waitFor("id:settings-remove-extension-confirm");
  await app.press("id:settings-remove-extension-confirm");
  await app.waitUntil(() => actions.includes("remove:linear") && !app.shows("id:settings-ext-row-linear"));

  // One-click Install for bundled optional Amp extension.
  await app.press("id:settings-ext-install-amp");
  await app.waitUntil(() => actions.includes("install:bundled:amp") && app.shows("id:settings-ext-row-amp"));
});

test("Settings search filters and navigates panes, persists updates.mode, resets recording on tab switch, and deduplicates island tiles", async () => {
  let updatesMode = "ask";
  let islandModules: string[] = ["shelf", "shelf", "ai-usage/limits", "servers"];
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
    host: {},
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Extensions.list": () => MOCK_EXTENSIONS,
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
    ["hotkey", "id:hotkeys-pane"],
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

  // Island tiles deduplicate repeated entries and move cleanly within bounds.
  await app.press("id:settings-island");
  await app.waitFor("id:island-tile-up-shelf");
  expect(app.shows("id:island-tile-up-ai-usage/limits")).toBe(true);
  expect(app.shows("id:island-tile-down-servers")).toBe(true);
  await app.press("id:island-tile-down-shelf");
  await app.waitUntil(() => JSON.stringify(islandModules) === JSON.stringify(["ai-usage/limits", "shelf", "servers"]));

  // Switching directly between two ChordRecorders keeps recording active, and switching tabs resets it so Esc closes Settings.
  await app.press("id:settings-hotkeys");
  await app.waitFor("id:onboarding-record");
  await app.press("id:hotkeys-new-shortcut");
  await app.waitFor("id:record-shortcut");
  await app.press("id:onboarding-record");
  await app.waitFor("id:onboarding-record-capture");
  await app.press("id:record-shortcut");
  await app.waitFor("id:record-shortcut-capture");
  await app.press("id:settings-general");
  await app.waitFor("id:updates-mode-install");
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.window("settings").state()?.visible);
});

test("Windows capabilities hide macOS-only panes and adapt shortcuts, labels, and keycaps", async () => {
  const winCaps = {
    os: "windows" as const,
    configDisplayDir: "%APPDATA%\\bip",
    fileManagerName: "Explorer",
    trashName: "Recycle Bin",
    settingsAppName: "Windows Settings",
    modifierStyle: "windows" as const,
    audioMaxVolume: 100,
    supportsSwitcher: false,
    supportsIsland: false,
    supportsPermissionsPane: false,
    supportsAccessibilityPrompt: false,
    supportsScreenRecordingPrompt: false,
    supportsAudioRecordingPrompt: false,
    supportsPasteboardPermission: false,
    supportsQuickLook: false,
    supportsPackageContents: false,
    supportsHaptics: false,
    supportsLidSetup: false,
    supportsThermalGuard: false,
    supportsTranslation: false,
  };

  const prev = profile();
  try {
    profile.set({
      files: false,
      sites: {},
      currency: "USD",
      bindings: [],
      sources: {},
      values: {},
      capabilities: winCaps,
    });

    expect(formatChordParts("cmd+space")).toEqual(["Win", "Space"]);
    expect(formatChordParts("ctrl+shift+c")).toEqual(["Ctrl", "Shift", "C"]);
    expect(formatChordParts("alt+2")).toEqual(["Alt", "2"]);

    const fileActions = actions(["reveal", "open", "quick-look", "contents", "copy-file", "trash"]);
    expect(fileActions.map(a => a.id)).toEqual(["reveal", "open", "copy-file", "trash"]);
    expect(fileActions.find(a => a.id === "reveal")?.label).toBe("Show in Explorer");
    expect(fileActions.find(a => a.id === "trash")?.label).toBe("Move to Recycle Bin");
    expect(fileActions.find(a => a.id === "copy-file")?.shortcut).toBe("shift+mod+c");
    const suppressed = suppressConflictingActions(fileActions, { "ctrl+shift+c": "clipboard.history" });
    expect(suppressed.find(a => a.id === "copy-file")?.shortcut).toBeUndefined();
  } finally {
    profile.set(prev);
  }

  let savedHotkeys: Record<string, string> = {};
  const makeState = () => ({
    values: { hotkeys: savedHotkeys },
    sites: {},
    sources: {},
    files: false,
    bindings: [],
    currency: "USD",
    capabilities: winCaps,
  });

  const app = await open("../App.tsx", {
    platform: "windows",
    modules: {
      "bip-native": {
        "Bip.start": makeState,
        "Bip.refresh": makeState,
        "Bip.edit": (section: string, key: string, value: unknown) => {
          if (section === "hotkeys") {
            if (value == null) delete savedHotkeys[key];
            else savedHotkeys[key] = String(value);
          }
          return makeState();
        },
        "Bip.request": (req: { method: string }) => {
          if (req.method === "power.status") {
            return { active: false, label: "Off", remaining: null, source: "", lid: false, lidReady: false, withheld: false, accessibility: true };
          }
          if (req.method === "commands.list" || req.method === "commands.targets") return [];
          return null;
        },
        "Bip.login": () => "Unavailable",
        "Extensions.list": () => [],
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.waitFor("id:settings-general");

  // macOS-only App Switcher, Dynamic Island, and Permissions panes are hidden on Windows.
  expect(app.shows("id:settings-switcher")).toBe(false);
  expect(app.shows("id:settings-island")).toBe(false);
  expect(app.shows("id:settings-permissions")).toBe(false);
  expect(app.shows("id:settings-hotkeys")).toBe(true);

  // Toggle onboarding suggests Alt+Space (not ⌘Space) and hides macOS Spotlight link.
  await app.waitFor("Use Alt+Space");
  expect(app.shows("id:onboarding-keyboard-settings")).toBe(false);

  // Keep Awake hides macOS lid setup & thermal guard on Windows.
  await app.press("id:settings-keep_awake");
  await app.waitFor("id:power-session-heading");
  expect(app.shows("id:power-setup")).toBe(false);
  expect(app.shows("id:power-stop_when_hot")).toBe(false);
});

test("KeepAwake unplug_delay parser, Windows shortcut hints, and Windows file:// Quicklink encoding handle edge cases", () => {
  // KeepAwake duration parsing: "2m" -> 120s (not 2s), "" / invalid -> 0s (not NaN)
  expect(parseUnplugDelaySeconds("2m")).toBe(120);
  expect(parseUnplugDelaySeconds("15s")).toBe(15);
  expect(parseUnplugDelaySeconds("1h")).toBe(3600);
  expect(parseUnplugDelaySeconds("")).toBe(0);
  expect(parseUnplugDelaySeconds(undefined)).toBe(0);
  expect(parseUnplugDelaySeconds("bogus")).toBe(0);

  // Quicklinks RFC 8089 file:// URI encoding for POSIX, Windows drive, and Windows UNC paths
  expect(encodeFileQuicklink("/Users/me/My Notes.md")).toBe("file:///Users/me/My%20Notes.md");
  expect(encodeFileQuicklink("C:\\Users\\My Docs\\note #1.txt")).toBe("file:///C:/Users/My%20Docs/note%20%231.txt");
  expect(encodeFileQuicklink("D:/Work/Specs")).toBe("file:///D:/Work/Specs");
  expect(encodeFileQuicklink("\\\\fileserver\\shared\\my doc.pdf")).toBe("file://fileserver/shared/my%20doc.pdf");

  // Windows shortcut hint formatting never produces "Ctrl+Ctrl+↵" and maps Return -> Enter
  const prev = profile();
  try {
    profile.set({
      files: false,
      sites: {},
      currency: "USD",
      bindings: [],
      sources: {},
      values: {},
      capabilities: { modifierStyle: "windows" },
    });
    expect(formatShortcutHint("⌃⌘↵")).toBe("Ctrl+Alt+↵");
    expect(formatShortcutHint("⌘Return")).toBe("Ctrl+Enter");
    expect(formatShortcutHint("⌘↵")).toBe("Ctrl+↵");
    expect(formatShortcutHint("⇧⌘C")).toBe("Shift+Ctrl+C");
    expect(formatShortcutHint("⌥↵")).toBe("Alt+↵");
    expect(formatShortcutHint("⌃X")).toBe("Ctrl+X");

    profile.set({
      files: false,
      sites: {},
      currency: "USD",
      bindings: [],
      sources: {},
      values: {},
      capabilities: { modifierStyle: "mac" },
    });
    expect(formatShortcutHint("⌃⌘↵")).toBe("⌃⌘↵");
    expect(formatShortcutHint("⌘Return")).toBe("⌘Return");
  } finally {
    profile.set(prev);
  }
});
