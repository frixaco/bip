import { describe, expect, test } from "nsh/test";
import { advance, fastForward, find, findGone, openHarness } from "./harness/app";
import {
  AI_USAGE_EXT_FIXTURE,
  AMP_EXT_FIXTURE,
  WINDOWS_CAPABILITIES,
  makeProfile,
  mockClipboardOff,
  mockPowerOff,
} from "./harness/fixtures";

describe("Settings component suites", () => {
  test("monochrome sidebar, ConfigGear tooltip without inline TOML paths, and Keep Awake session header", async () => {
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

    const app = await openHarness("./harness/settings-host.tsx", {
      bipNative: {
        "Bip.start": makeProfile({
          values: {
            hotkeys: { "cmd+space": "bip.toggle" },
            launcher: { reopen_within: "30s" },
            keep_awake: { lid_closed: true, display_may_sleep: true },
          },
          sources: {
            "launcher.reopen_within": "config.toml",
            "keep_awake.lid_closed": "hosts/studio.toml",
          },
        }),
        "Bip.request": (req: { method: string }) => {
          if (req.method === "power.status") return powerState;
          if (req.method === "power.start") {
            powerState = { ...powerState, source: "Manual", remaining: 6120, label: "1h 42m" };
            return powerState;
          }
          return null;
        },
      },
    });

    await find(app, "role:navigation[Settings navigation]");
    expect(app.texts().some(t => t.includes("config.toml") || t.includes("~/.config/bip"))).toBe(false);

    const configGear = "Can be configured in ~/.config/bip/config.toml";
    expect(app.accessibility(`label:${configGear}`)?.name).toBe(configGear);
    await app.hover(`label:${configGear}`);
    await advance(app, 300);
    expect(app.texts()).toContain(configGear);

    await app.press("role:navigation[Settings navigation] >> label:Keep Awake");
    await find(app, "Session active");
    expect(app.texts()).toContain("On power");
    for (const forbidden of ["Hot Guard", "Ready", "hosts/studio.toml"]) {
      expect(app.texts()).not.toContain(forbidden);
    }
    const hostGear = "Can be configured in ~/.config/bip/hosts/studio.toml";
    expect(app.accessibility(`label:${hostGear}`)?.name).toBe(hostGear);

    await app.press("label:2h");
    await find(app, "1h 42m");
    expect(app.texts()).toContain("Session active");
  });

  test("interactive chord recorder captures shortcuts, cancels on Escape without closing Settings, creates and deletes custom commands, and shows conflicts", async () => {
    const hotkeys: Record<string, string> = { "cmd+space": "bip.toggle" };
    const aliases: Record<string, string> = {};
    const scripts: Array<{ id: string; slug: string; title: string; command: string; icon?: string; cwd?: string; mode?: string; args?: string[] }> = [];

    const currentProfile = () =>
      makeProfile({
        values: { hotkeys: { ...hotkeys }, aliases: { ...aliases } },
        bindings: ["Could not register cmd+shift+c: already in use by another app"],
      });

    const app = await openHarness("./harness/settings-host.tsx", {
      host: {},
      storage: { "harness.section": "hotkeys" },
      bipNative: {
        "Bip.start": currentProfile,
        "Bip.refresh": currentProfile,
        "Bip.edit": (sec: string, key: string, value: string | null) => {
          const target = sec === "hotkeys" ? hotkeys : aliases;
          if (value === null) delete target[key];
          else target[key] = value;
          return currentProfile();
        },
        "Bip.request": (req: { method: string; slug?: string; title?: string; command?: string }) => {
          if (req.method === "commands.list") return [...scripts];
          if (req.method === "commands.targets") {
            return [
              { id: "bip.toggle", label: "Open Bip", kind: "Command" },
              { id: "clipboard.history", label: "Clipboard History", kind: "Command" },
              ...scripts.map(s => ({ id: s.id, label: s.title, kind: "Script" })),
            ];
          }
          if (req.method === "commands.save") {
            const slug = (req.title ?? "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
            const entry = { id: `cmd:${slug}`, slug, title: req.title ?? "", command: req.command ?? "" };
            scripts.push(entry);
            return entry;
          }
          if (req.method === "commands.delete") {
            const idx = scripts.findIndex(s => s.slug === req.slug);
            if (idx >= 0) {
              const [removed] = scripts.splice(idx, 1);
              for (const [k, v] of Object.entries(hotkeys)) {
                if (v === removed.id) delete hotkeys[k];
              }
            }
            return null;
          }
          return null;
        },
      },
    });

    await find(app, "role:alert[Shortcut registration conflict]");
    expect(app.texts()).toContain("Could not register cmd+shift+c: already in use by another app");

    // Record shortcut picker: Escape cancels recording without closing Settings
    await app.press("label:New Shortcut");
    await find(app, "Record…");
    await app.press("Record…");
    await find(app, "label:Recording shortcut. Press a key combination or Escape to cancel.");
    await app.keyboard.press("escape");
    await find(app, "Record…");
    expect(app.windowIds()).toContain("settings");

    // Capture chord via native host event, then clear it and close picker
    await app.press("Record…");
    await find(app, "label:Recording shortcut. Press a key combination or Escape to cancel.");
    await app.host.send("hotkey-captured", "alt+1");
    await find(app, "label:Clear");
    await app.press("label:Clear");
    await findGone(app, "label:Clear");
    await app.press("label:Close shortcut picker");

    // Create custom command with hotkey and alias
    await app.press("label:New Command");
    await find(app, "label:Command name");
    await app.type("label:Command name", "Helium (MCP)");
    await app.type("label:Shell command", 'open -a "Helium" --args --remote-debugging-port=9222');
    await app.press("label:Record…");
    await find(app, "label:Recording shortcut. Press a key combination or Escape to cancel.");
    await app.host.send("hotkey-captured", "alt+2");
    await app.type("label:Command alias", "hmcp");
    await app.press("label:Save Command");

    await find(app, "Helium (MCP)");
    expect(hotkeys["alt+2"]).toBe("cmd:helium-mcp");
    expect(aliases["cmd:helium-mcp"]).toBe("hmcp");

    // Delete custom command with confirmation
    await app.press("label:Delete Helium (MCP)");
    await find(app, "Delete Helium (MCP)?");
    await app.press("label:Confirm delete Helium (MCP)");
    await findGone(app, "Helium (MCP)");
    expect(hotkeys["alt+2"]).toBeUndefined();
  });

  test("first-run toggle-hotkey onboarding opens Keyboard Shortcuts and binds ⌘Space, and failed rebind preserves previous chord", async () => {
    const hotkeys: Record<string, string> = {};
    const performed: string[] = [];

    const onboardingApp = await openHarness("./harness/settings-host.tsx", {
      host: {},
      storage: { "harness.section": "hotkeys" },
      bipNative: {
        "Bip.start": () => makeProfile({ values: { hotkeys: { ...hotkeys } } }),
        "Bip.find": (id: string) =>
          id === "com.apple.Keyboard-Settings.extension"
            ? { id, label: "Keyboard", kind: "System Settings", group: "Suggestions", actions: ["open"], target: "" }
            : null,
        "Bip.perform": (id: string, _q: string, action: string) => {
          performed.push(`${id}:${action}`);
          return null;
        },
        "Bip.edit": (_sec: string, key: string, value: string | null) => {
          if (value === null) delete hotkeys[key];
          else hotkeys[key] = value;
          return makeProfile({ values: { hotkeys: { ...hotkeys } } });
        },
      },
    });

    await find(onboardingApp, "label:Use ⌘Space");
    await onboardingApp.press("label:Open Keyboard Shortcuts");
    expect(performed).toEqual(["com.apple.Keyboard-Settings.extension:open"]);

    await onboardingApp.press("label:Use ⌘Space");
    await findGone(onboardingApp, "label:Use ⌘Space");
    expect(hotkeys["cmd+space"]).toBe("bip.toggle");
    expect(onboardingApp.texts()).toContain("⌘ Space");

    // Failed rebind preserves the previous hotkey without deleting it first
    const editAttempts: Array<{ section: string; key: string; value: unknown }> = [];
    const preserved = { "cmd+space": "bip.toggle" };
    const failApp = await openHarness("./harness/settings-host.tsx", {
      host: {},
      storage: { "harness.section": "hotkeys" },
      bipNative: {
        "Bip.start": () => makeProfile({ values: { hotkeys: { ...preserved } } }),
        "Bip.edit": (sec: string, key: string, value: unknown) => {
          editAttempts.push({ section: sec, key, value });
          throw new Error("Could not write config.toml");
        },
      },
    });

    await find(failApp, "⌘ Space");
    await failApp.press("⌘ Space");
    await find(failApp, "label:Recording shortcut. Press a key combination or Escape to cancel.");
    await failApp.host.send("hotkey-captured", "alt+space");
    await find(failApp, "Error: Could not write config.toml");
    expect(editAttempts).toEqual([{ section: "hotkeys", key: "alt+space", value: "bip.toggle" }]);
    expect(preserved).toEqual({ "cmd+space": "bip.toggle" });
  });

  test("Surfaces unified island tiles/indicators, Widgets drag resize, Mixer Discord/Teams opt-in, and Switcher persist cleanly", async () => {
    const state = {
      hotkeys: { "cmd+space": "bip.toggle" },
      island: {
        enabled: true,
        show_awake: true,
        show_servers: true,
        show_shelf: true,
        show_media_hud: true,
        modules: ["ai-usage/limits", "servers", "shelf"] as string[],
      },
      mixer: { allow_excluded: [] as string[] },
      switcher: { enabled: true, window_pictures: true, hide_apps_without_windows: "all" },
      launcher: { widgets: [["ai-usage/limits:8", "keep-awake:4"]] },
    };
    const edits: Array<{ section: string; key: string; value: unknown }> = [];

    const cloneState = () => JSON.parse(JSON.stringify(state));
    const app = await openHarness("./harness/settings-host.tsx", {
      bipNative: {
        "Bip.start": () => makeProfile({ values: cloneState() }),
        "Extensions.list": () => [AI_USAGE_EXT_FIXTURE, AMP_EXT_FIXTURE],
        "Bip.edit": (sec: string, key: string, value: unknown) => {
          edits.push({ section: sec, key, value });
          (state as Record<string, Record<string, unknown>>)[sec][key] = value;
          return makeProfile({ values: cloneState() });
        },
      },
    });

    // General: Mixer Discord/Teams opt-in toggles
    await find(app, "label:Allow Discord in Volume Mixer");
    await app.press("label:Allow Discord in Volume Mixer");
    expect(state.mixer.allow_excluded).toContain("com.hnc.Discord");
    await app.press("label:Allow Microsoft Teams in Volume Mixer");
    expect(state.mixer.allow_excluded).toContain("com.hnc.Discord");
    expect(state.mixer.allow_excluded).toContain("com.microsoft.teams2");
    await app.press("label:Allow Discord in Volume Mixer");
    expect(state.mixer.allow_excluded).not.toContain("com.hnc.Discord");
    expect(state.mixer.allow_excluded).toContain("com.microsoft.teams2");

    // Dynamic Island: indicators + tile reorder + extension toggle
    await app.press("role:navigation[Settings navigation] >> label:Dynamic Island");
    await find(app, "label:Keep Awake pill");
    for (const legacy of ["Amp threads", "Agent sounds", "AI limits tile"]) {
      expect(app.texts()).not.toContain(legacy);
    }

    await app.press("label:Keep Awake pill");
    expect(state.island.show_awake).toBe(false);
    await app.press("label:Volume & brightness HUD");
    expect(state.island.show_media_hud).toBe(false);

    await app.press("label:Move AI Limits down");
    expect(state.island.modules).toEqual(["servers", "ai-usage/limits", "shelf"]);
    await app.press("label:Move File Shelf up");
    expect(state.island.modules).toEqual(["servers", "shelf", "ai-usage/limits"]);

    await app.press("label:Amp Threads");
    expect(state.island.modules).toEqual(["servers", "shelf", "ai-usage/limits", "amp/threads"]);

    await app.press("label:AI Limits");
    await app.press("label:Dev Servers");
    await app.press("label:File Shelf");
    expect(state.island.show_servers).toBe(false);
    expect(state.island.show_shelf).toBe(false);
    expect(state.island.modules).toEqual(["amp/threads"]);

    // Widgets pane: stage, resize drag, zero legacy copy
    await app.press("role:navigation[Settings navigation] >> label:Widgets");
    await find(app, "role:region[Widgets layout stage]");
    for (const legacy of ["Now Playing", "Available Widgets", "Swap cards", "Read AI limits"]) {
      expect(app.texts()).not.toContain(legacy);
    }
    expect(app.shows("label:Resize AI Limits")).toBe(true);
    await app.drag("label:Resize AI Limits", { x: -110, y: 0 });
    const widgetEdit = edits.find(e => e.section === "launcher" && e.key === "widgets");
    expect(widgetEdit).toBeDefined();
    expect(widgetEdit?.value).not.toEqual([["ai-usage/limits:8", "keep-awake:4"]]);

    // Switcher pane: zero H/Q shortcut claims
    await app.press("role:navigation[Settings navigation] >> label:App Switcher");
    await find(app, "label:Use ⌘Tab");
    expect(app.texts().some(t => /\bH\b.*\bQ\b|Press H to hide|Press Q to quit/i.test(t))).toBe(false);
  });

  test("Settings Extensions tab shows version, running/idle status, inline settings, verify, update, delete, and bundled install", async () => {
    const savedSettings: Array<[string, string, unknown]> = [];
    const updated: string[] = [];
    const removed: string[] = [];
    const installed: string[] = [];

    let rows = [
      AI_USAGE_EXT_FIXTURE,
      {
        name: "linear",
        title: "Linear",
        version: "0.4.2",
        bundled: false,
        installed: true,
        source: "git",
        canUpdate: true,
        enabled: true,
        approved: true,
        commands: [{ id: "ext:linear/show", title: "Linear", action: false }],
        search: false,
        background: [],
        launcher: [],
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
        ...AMP_EXT_FIXTURE,
        installed: false,
        enabled: false,
        approved: false,
        running: false,
      },
    ];

    const app = await openHarness("./harness/settings-host.tsx", {
      storage: { "harness.section": "extensions" },
      bipNative: {
        "Extensions.list": () => rows,
        "Extensions.setSetting": (name: string, key: string, value: unknown) => {
          savedSettings.push([name, key, value]);
        },
        "Extensions.verify": (name: string) => ({
          ok: true, name, title: "AI Usage", permissions: [], entries: 2, error: null,
        }),
        "Extensions.update": (name: string) => {
          updated.push(name);
          rows = rows.map(r => (r.name === name ? { ...r, version: "0.5.0", canUpdate: false } : r));
        },
        "Extensions.remove": (name: string) => {
          removed.push(name);
          rows = rows.filter(r => r.name !== name);
        },
        "Extensions.install": (source: string) => {
          installed.push(source);
          if (source === "bundled:amp") {
            rows = rows.map(r => (r.name === "amp" ? { ...r, installed: true, enabled: true, approved: true } : r));
          }
        },
      },
    });

    await find(app, "v1.0.0");
    expect(app.texts()).toContain("v0.4.2");
    expect(app.texts()).toContain("Running");
    expect(app.texts()).toContain("Idle");
    expect(app.texts()).not.toContain("Available Built-in");

    // Inline settings drawer
    await app.press("label:Expand AI Usage");
    await find(app, "Low Quota Warning");
    await app.press("30");
    expect(savedSettings).toEqual([["ai-usage", "limit_warning", "30"]]);

    // Verify
    await app.press("label:Verify AI Usage");
    await find(app, "Verified · 2 entries");

    // Update git extension
    await app.press("label:Update Linear");
    await find(app, "v0.5.0");
    expect(updated).toEqual(["linear"]);

    // Delete git extension with confirmation
    await app.press("label:Delete Linear");
    await find(app, "Delete Linear?");
    await app.press("role:alertdialog[Delete Linear?] >> Delete");
    await findGone(app, "v0.5.0");
    expect(removed).toEqual(["linear"]);

    // One-click bundled install
    await app.press("label:Install Amp");
    await findGone(app, "label:Install Amp");
    expect(installed).toEqual(["bundled:amp"]);
    expect(app.texts()).toContain("Amp");
  });

  test("Settings search filters panes, persists updates.mode, shows paused Keep Awake header, deduplicates island tiles, and resets recording on tab switch", async () => {
    let updatesMode = "ask";
    let islandModules = ["shelf", "shelf", "ai-usage/limits", "servers"];

    const currentProfile = () =>
      makeProfile({
        values: {
          hotkeys: {},
          updates: { mode: updatesMode },
          island: { enabled: true, modules: [...islandModules], show_servers: true, show_shelf: true },
          keep_awake: { lid_closed: true, display_may_sleep: true },
        },
      });

    const app = await openHarness("./harness/settings-host.tsx", {
      host: {},
      bipNative: {
        "Bip.start": currentProfile,
        "Extensions.list": () => [AI_USAGE_EXT_FIXTURE, AMP_EXT_FIXTURE],
        "Bip.request": (req: { method: string }) => {
          if (req.method === "power.status") {
            return { ...mockPowerOff(), active: true, paused: true, label: "Paused" };
          }
          if (req.method === "accessibility.status") return { granted: true, settingsFront: false };
          return null;
        },
        "Bip.edit": (sec: string, key: string, value: unknown) => {
          if (sec === "updates" && key === "mode") updatesMode = String(value);
          if (sec === "island" && key === "modules" && Array.isArray(value)) islandModules = value as string[];
          return currentProfile();
        },
      },
    });

    await find(app, "label:Search settings");
    const searchChecks: Array<[string, string]> = [
      ["lid", "Session paused"],
      ["island", "label:Show Dynamic Island"],
      ["switcher", "label:Use ⌘Tab"],
      ["hotkey", "label:New Command"],
      ["update", "Install"],
      ["discord", "label:Allow Discord in Volume Mixer"],
      ["zzznomatch", "role:status[No matching settings]"],
    ];
    for (const [term, expected] of searchChecks) {
      await app.clear("label:Search settings");
      await app.type("label:Search settings", term);
      await find(app, expected);
    }
    await app.press("label:Clear settings search");
    expect(app.value("label:Search settings")).toBe("");

    // updates.mode persistence
    await app.press("role:navigation[Settings navigation] >> label:General");
    await app.press("Install");
    expect(updatesMode).toBe("install");
    await app.press("Off");
    expect(updatesMode).toBe("off");

    // Paused Keep Awake header has no duplicate "Paused" suffix
    await app.press("role:navigation[Settings navigation] >> label:Keep Awake");
    await find(app, "Session paused");
    expect(app.texts()).not.toContain("Paused");

    // Island tile deduplication & reorder
    await app.press("role:navigation[Settings navigation] >> label:Dynamic Island");
    await find(app, "label:Move File Shelf down");
    await app.press("label:Move File Shelf down");
    expect(islandModules).toEqual(["ai-usage/limits", "shelf", "servers"]);

    // ChordRecorder focus handoff & tab-switch reset so Escape closes Settings
    await app.press("role:navigation[Settings navigation] >> label:Hotkeys");
    await app.press("label:New Shortcut");
    await app.press("label:Record Custom…");
    await find(app, "label:Recording shortcut. Press a key combination or Escape to cancel.");
    await app.press("Record…");
    await find(app, "label:Recording shortcut. Press a key combination or Escape to cancel.");

    await app.press("role:navigation[Settings navigation] >> label:General");
    await app.keyboard.press("escape");
    expect(app.window("settings").state()?.visible).toBeFalsy();
  });

  test("choosing a three-month clipboard retention saves months rather than days or minutes", async () => {
    const edits: unknown[][] = [];
    const app = await openHarness("./harness/settings-host.tsx", {
      storage: { "harness.section": "clipboard" },
      bipNative: {
        "Bip.clipboard": mockClipboardOff,
        "Bip.edit": (group: string, key: string, value: string) => {
          edits.push([group, key, value]);
          return makeProfile({ values: { clipboard: { keep: value } } });
        },
      },
    });
    await find(app, "Forever");
    await app.press("label:Keep unpinned items");
    await app.press("3 months");
    expect(edits).toEqual([["clipboard", "keep", "3mo"]]);
    await find(app, "3 months");
  });

  test("Windows capabilities hide macOS-only panes and adapt onboarding and Keep Awake controls", async () => {
    const app = await openHarness("./harness/settings-host.tsx", {
      platform: "windows",
      bipNative: {
        "Bip.start": makeProfile({
          capabilities: WINDOWS_CAPABILITIES,
          values: { hotkeys: {} },
        }),
      },
    });

    await find(app, "role:navigation[Settings navigation]");
    expect(app.shows("role:navigation[Settings navigation] >> label:App Switcher")).toBe(false);
    expect(app.shows("role:navigation[Settings navigation] >> label:Dynamic Island")).toBe(false);
    expect(app.shows("role:navigation[Settings navigation] >> label:Permissions")).toBe(false);
    expect(app.shows("role:navigation[Settings navigation] >> label:Hotkeys")).toBe(true);

    await app.press("role:navigation[Settings navigation] >> label:Hotkeys");
    await find(app, "Use Alt+Space");
    expect(app.shows("label:Open Keyboard Shortcuts")).toBe(false);

    await app.press("role:navigation[Settings navigation] >> label:Keep Awake");
    await find(app, "Allow the display to sleep");
    expect(app.shows("Set Up…")).toBe(false);
    expect(app.shows("label:Stop when the Mac gets hot")).toBe(false);
  });

  test("Accessibility, media keys, switcher previews, and Permissions pane poll grants without auto-opening Settings", async () => {
    // 1. Media keys toggle never auto-opens System Settings; reveal & poll grant works
    let mediaEnabled = false;
    let axGranted = false;
    const opened: string[] = [];

    const axApp = await openHarness("./harness/settings-host.tsx", {
      storage: { "harness.section": "island" },
      bipNative: {
        "Bip.start": () => makeProfile({
          values: { island: { enabled: true, media_keys: mediaEnabled } },
          needsAccessibility: mediaEnabled,
        }),
        "Bip.refresh": () => makeProfile({
          values: { island: { enabled: true, media_keys: mediaEnabled } },
          needsAccessibility: mediaEnabled && !axGranted,
        }),
        "Bip.edit": (group: string, key: string, value: boolean) => {
          expect([group, key]).toEqual(["island", "media_keys"]);
          mediaEnabled = value;
          return makeProfile({
            values: { island: { enabled: true, media_keys: mediaEnabled } },
            needsAccessibility: mediaEnabled,
          });
        },
        "Bip.request": () => ({ granted: axGranted, settingsFront: true }),
        "Bip.provider": (name: string) => { opened.push(name); return null; },
      },
    });

    await find(axApp, "label:Volume and brightness keys");
    expect(axApp.texts()).not.toContain("Open Settings");
    await axApp.press("label:Volume and brightness keys");
    await find(axApp, "Open Settings");
    expect(opened).toEqual([]);

    await axApp.press("Open Settings");
    expect(opened).toEqual(["accessibility"]);
    await axApp.press("label:Volume and brightness keys");
    await findGone(axApp, "Open Settings");

    // 2. Switcher: reveal bundle + live poll grant + Allow Previews + hide_apps_without_windows
    let swAxGranted = false;
    const swOpened: string[] = [];
    const swState: Record<string, unknown> = { enabled: false, window_pictures: true, hide_apps_without_windows: "all" };

    const swApp = await openHarness("./harness/settings-host.tsx", {
      storage: { "harness.section": "switcher" },
      bipNative: {
        "Bip.start": () => makeProfile({ values: { switcher: { ...swState } }, screenAccess: false }),
        "Bip.refresh": () => makeProfile({ values: { switcher: { ...swState } }, screenAccess: false }),
        "Bip.edit": (group: string, key: string, value: unknown) => {
          expect(group).toBe("switcher");
          swState[key] = value;
          return makeProfile({ values: { switcher: { ...swState } }, screenAccess: false });
        },
        "Bip.request": () => ({ granted: swAxGranted, settingsFront: true }),
        "Bip.provider": (name: string) => { swOpened.push(name); return null; },
      },
    });

    await find(swApp, "macOS handles ⌘Tab.");
    await swApp.press("Show Bip in Finder");
    await swApp.press("Open Settings");
    expect(swApp.texts()).not.toContain("Allowed");
    swAxGranted = true;
    await fastForward(swApp, 800);
    await find(swApp, "Allowed");
    expect(swOpened).toEqual(["reveal-bip", "accessibility"]);
    expect(swApp.texts()).not.toContain("Open Settings");

    await swApp.press("label:Use ⌘Tab");
    await find(swApp, "Allow Previews");
    expect(swOpened).toEqual(["reveal-bip", "accessibility"]);
    await swApp.press("Allow Previews");
    expect(swOpened).toEqual(["reveal-bip", "accessibility", "screen-recording"]);
    await swApp.press("label:Window previews");
    await findGone(swApp, "Allow Previews");
    await swApp.press("None");
    await find(swApp, "macOS handles ⌘Tab.");
    expect(swState).toEqual({ enabled: true, window_pictures: false, hide_apps_without_windows: "none" });
    await swApp.press("Finder");
    await find(swApp, "Bip steps in only when Finder has no windows.");

    // 3. Media key conflict recheck without permission prompt
    let refreshWhy = "";
    const conflictApp = await openHarness("./harness/settings-host.tsx", {
      storage: { "harness.section": "island" },
      bipNative: {
        "Bip.start": makeProfile({
          values: { island: { enabled: true, media_keys: true } },
          mediaKeyError: "Paused while Vorssaint is running.",
        }),
        "Bip.refresh": (why: string) => {
          refreshWhy = why;
          return makeProfile({ values: { island: { enabled: true, media_keys: true } } });
        },
      },
    });
    await find(conflictApp, "Paused while Vorssaint is running.");
    expect(conflictApp.texts()).not.toContain("Open Settings");
    await conflictApp.press("Check Again");
    await find(conflictApp, "Bip handles these keys while the island is visible.");
    expect(refreshWhy).toBe("accessibility");
    expect(conflictApp.texts()).not.toContain("Paused while Vorssaint is running.");
  });

  test("Permissions pane inspects status, polls grants, toggles clipboard, refreshes, and Start at Login covers all 4 states", async () => {
    let axGranted = false;
    let clipRunning = false;
    let clipAlways = false;
    let loginChecks = 0;
    const providers: string[] = [];
    const refreshes: string[] = [];

    const permApp = await openHarness("./harness/settings-host.tsx", {
      storage: { "harness.section": "permissions" },
      bipNative: {
        "Bip.start": () => makeProfile({ needsAccessibility: !axGranted, screenAccess: false, audioAccess: false }),
        "Bip.refresh": (why: string) => {
          refreshes.push(why);
          return makeProfile({ needsAccessibility: !axGranted, screenAccess: false, audioAccess: false });
        },
        "Bip.login": () => { loginChecks++; return "Disabled"; },
        "Bip.provider": (name: string) => { providers.push(name); return null; },
        "Bip.request": (req: { method: string }) =>
          req.method === "accessibility.status" ? { granted: axGranted, settingsFront: true } : null,
        "Bip.clipboard": (action: string) => {
          if (action === "enable") clipRunning = true;
          if (action === "request") clipAlways = true;
          return { enabled: clipRunning, consented: clipRunning, always_allowed: clipAlways, running: clipRunning, warning: null, bytes: 0 };
        },
      },
    });

    await find(permApp, "Not granted");
    await permApp.press("Show Bip in Finder");
    await permApp.press("label:Open Settings Accessibility");
    axGranted = true;
    await fastForward(permApp, 800);
    await find(permApp, "Allowed");

    await permApp.press("label:Open Settings Screen Recording");
    await permApp.press("label:Open Settings System Audio");
    expect(providers).toEqual(["reveal-bip", "accessibility", "screen-recording", "audio"]);

    await permApp.press("label:Capture clipboard history");
    expect(clipRunning).toBe(true);
    await permApp.press("Request Pasteboard Access");
    await find(permApp, "Pasteboard access is set to Always Allow.");
    expect(permApp.shows("Request Pasteboard Access")).toBe(false);

    const beforeRefresh = loginChecks;
    await permApp.press("Refresh Status");
    expect(refreshes).toContain("config");
    expect(loginChecks).toBeGreaterThan(beforeRefresh);

    // Start at login states: Enabled, Disabled, RequiresApproval, Unavailable
    const cases: Array<{ state: string; checked: string; disabled: boolean; note: string; toggle?: boolean }> = [
      { state: "Enabled", checked: "true", disabled: false, note: "Restart after a crash. Turning this off may quit Bip." },
      { state: "Disabled", checked: "false", disabled: false, note: "Restart after a crash. Turning this off may quit Bip.", toggle: true },
      { state: "RequiresApproval", checked: "true", disabled: false, note: "Allow Bip in System Settings → Login Items." },
      { state: "Unavailable", checked: "false", disabled: true, note: "Install Bip to start at login." },
    ];
    for (const c of cases) {
      let enabledCalls = 0;
      const loginApp = await openHarness("./harness/settings-host.tsx", {
        bipNative: {
          "Bip.login": (val?: boolean) => {
            if (val === true) { enabledCalls++; return "Enabled"; }
            return c.state;
          },
          "Bip.clipboard": mockClipboardOff,
        },
      });
      await find(loginApp, "label:Start at login");
      const node = loginApp.accessibility("label:Start at login");
      expect(node?.checked).toBe(c.checked);
      expect(node?.disabled).toBe(c.disabled);
      expect(loginApp.texts()).toContain(c.note);
      if (c.toggle) {
        await loginApp.press("label:Start at login");
        expect(enabledCalls).toBe(1);
      }
    }
  });

  test("closed-lid setup waits for click, offers retry after refusal, and returns focus to requesting Settings window", async () => {
    const writes: boolean[] = [];
    let attempts = 0;

    const app = await openHarness("./harness/settings-host.tsx", {
      storage: { "harness.section": "keep_awake" },
      bipNative: {
        "Bip.start": makeProfile({ values: { keep_awake: { lid_closed: true } } }),
        "Bip.request": (req: { method: string }) => {
          if (req.method === "power.display" || req.method === "power.status") return null;
          expect(req.method).toBe("power.setup");
          if (++attempts === 1) throw new Error("Permission declined");
          return { active: false, label: "Off", lidReady: true, withheld: false };
        },
        "Bip.edit": (sec: string, key: string, val: boolean) => {
          expect([sec, key]).toEqual(["keep_awake", "lid_closed"]);
          writes.push(val);
          return makeProfile({ values: { keep_awake: { lid_closed: val } } });
        },
      },
    });

    await find(app, "Set Up…");
    expect(attempts).toBe(0);

    await app.press("Set Up…");
    await find(app, "Error: Permission declined");
    expect(writes).toEqual([false]);

    await app.press("Set Up…");
    await find(app, "Applies to manual and automatic sessions.");
    expect(writes).toEqual([false, true]);
    expect(attempts).toBe(2);
    expect(app.texts()).not.toContain("Set Up…");

    // Focus return in dedicated 2-window focus-stealing harness
    let approved = false;
    const focusApp = await openHarness("./harness/power-focus.tsx", {
      bipNative: {
        "Bip.request": (req: { method: string }) => {
          if (req.method === "power.display") return null;
          expect(req.method).toBe("power.setup");
          if (!approved) throw new Error("Permission declined");
          return { active: false, label: "Off", lidReady: true, withheld: false };
        },
        "Bip.edit": (_s: string, _k: string, lid_closed: boolean) =>
          makeProfile({ values: { keep_awake: { lid_closed } } }),
      },
    });
    const settingsWin = focusApp.window("settings");
    expect(settingsWin.state()?.focused).toBe(true);
    await focusApp.press("Start");
    expect(settingsWin.state()?.focused).toBe(false);

    await focusApp.press("Set Up…");
    await find(focusApp, "Error: Permission declined");
    expect(settingsWin.state()?.focused).toBe(true);

    approved = true;
    await focusApp.press("Set Up…");
    await find(focusApp, "Applies to manual and automatic sessions.");
    expect(settingsWin.state()?.focused).toBe(true);
  });
});
