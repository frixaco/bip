import { expect, open, test } from "nsh/test";
import { ONBOARDING_STORAGE_KEY } from "../src/onboarding/Onboarding";
import {
  SETTINGS_POSITION_KEY,
  clampSettingsOrigin,
  parseSettingsPosition,
} from "../src/settings/Settings";

test("parseSettingsPosition and clampSettingsOrigin keep Settings inside visible display bounds", () => {
  const primary = {
    primary: true,
    bounds: { origin: { x: 0, y: 0 }, size: { width: 1512, height: 982 } },
    visibleBounds: { origin: { x: 0, y: 37 }, size: { width: 1512, height: 870 } },
  };
  const external = {
    primary: false,
    bounds: { origin: { x: 1512, y: 0 }, size: { width: 1920, height: 1080 } },
    visibleBounds: { origin: { x: 1512, y: 25 }, size: { width: 1920, height: 1055 } },
  };

  expect(parseSettingsPosition(null)).toBeNull();
  expect(parseSettingsPosition("not-json")).toBeNull();
  expect(parseSettingsPosition(JSON.stringify({ x: "bad", y: 10 }))).toBeNull();
  expect(parseSettingsPosition(JSON.stringify({ x: 140, y: 80 }))).toEqual({ x: 140, y: 80 });

  // Saved position on primary display is preserved.
  expect(clampSettingsOrigin({ x: 200, y: 120 }, [primary])).toEqual({ x: 200, y: 120 });

  // Saved position on connected external display stays on external display.
  expect(clampSettingsOrigin({ x: 1800, y: 140 }, [primary, external])).toEqual({ x: 1800, y: 140 });

  // When external monitor is disconnected, coordinates clamp cleanly onto primary visibleBounds.
  expect(clampSettingsOrigin({ x: 1800, y: 140 }, [primary])).toEqual({
    x: 1512 - 920,
    y: 140,
  });

  // Negative/off-top coordinates clamp cleanly to visible top-left.
  expect(clampSettingsOrigin({ x: -300, y: -100 }, [primary])).toEqual({ x: 0, y: 37 });

  // Overflowing bottom-right clamps within visibleBounds.
  expect(clampSettingsOrigin({ x: 1400, y: 800 }, [primary])).toEqual({
    x: 1512 - 920,
    y: 37 + 870 - 600,
  });

  // Missing coordinates or displays fall back to centered placement.
  expect(clampSettingsOrigin(null, [primary])).toBe("center");
  expect(clampSettingsOrigin({ x: 100, y: 100 }, [])).toBe("center");
});

test("first-run onboarding opens on fresh launch, renders all 6 setup cards, polls accessibility, and persists completion", async () => {
  const openedProviders: string[] = [];
  const clipboardOps: string[] = [];
  const loginCalls: Array<boolean | undefined> = [];
  const hotkeys: Record<string, string> = {};
  let axGranted = false;
  let clipRunning = false;
  let clipAlwaysAllowed = false;
  let loginState = "NotRegistered";

  const state = () => ({
    values: { hotkeys: { ...hotkeys } },
    sources: {},
    bindings: [],
    needsAccessibility: !axGranted,
    screenAccess: false,
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.refresh": () => state(),
        "Bip.login": (enabled?: boolean | null) => {
          loginCalls.push(enabled ?? undefined);
          if (typeof enabled === "boolean") {
            loginState = enabled ? "Enabled" : "NotRegistered";
          }
          return loginState;
        },
        "Bip.provider": (name: string) => {
          openedProviders.push(name);
        },
        "Bip.request": ({ method }: { method: string }) => {
          if (method === "accessibility.status") {
            return { granted: axGranted, settingsFront: false };
          }
          if (method === "power.status") {
            return { active: false, paused: false, source: "", remaining: null, label: "Off", lid: false, lidReady: true, withheld: false, accessibility: axGranted };
          }
          return null;
        },
        "Bip.clipboard": (action: string) => {
          clipboardOps.push(action);
          if (action === "enable") clipRunning = true;
          if (action === "disable") clipRunning = false;
          if (action === "request") clipAlwaysAllowed = true;
          if (action === "status") {
            return {
              enabled: clipRunning,
              consented: clipRunning,
              always_allowed: clipAlwaysAllowed,
              running: clipRunning,
              bytes: 0,
            };
          }
          return "";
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

  // First-run launch opens the Onboarding window automatically.
  await app.waitFor("id:onboarding-title");
  expect(app.windowIds()).toContain("onboarding");
  expect(app.shows("id:onboarding-card-shortcut")).toBe(true);
  expect(app.shows("id:onboarding-card-accessibility")).toBe(true);
  expect(app.shows("id:onboarding-card-screen")).toBe(true);
  expect(app.shows("id:onboarding-card-audio")).toBe(true);
  expect(app.shows("id:onboarding-card-clipboard")).toBe(true);
  expect(app.shows("id:onboarding-card-login")).toBe(true);

  // Bind global shortcut with 1 click.
  await app.press("id:onboarding-shortcut-cmd-space");
  await app.waitUntil(() => hotkeys["cmd+space"] === "bip.toggle");
  await app.waitFor("id:onboarding-shortcut-status");

  // Accessibility starts Required, reveals Bip, opens Settings, and live-polls to Allowed.
  expect(app.texts()).toContain("Required");
  await app.press("id:onboarding-reveal-bip");
  await app.press("id:onboarding-grant-ax");
  expect(openedProviders).toContain("reveal-bip");
  expect(openedProviders).toContain("accessibility");
  axGranted = true;
  await app.waitFor("Allowed");

  // Screen Recording and System Audio open their System Settings panes.
  await app.press("id:onboarding-grant-screen");
  await app.press("id:onboarding-grant-audio");
  expect(openedProviders).toContain("screen-recording");
  expect(openedProviders).toContain("audio");

  // Clipboard toggle and pasteboard request work cleanly.
  await app.press("id:onboarding-clipboard");
  await app.waitUntil(() => clipRunning === true);
  await app.press("id:onboarding-clipboard-request");
  await app.waitFor("Always Allow");
  expect(clipboardOps).toContain("enable");
  expect(clipboardOps).toContain("request");

  // Start at Login toggle updates login registration.
  await app.press("id:onboarding-login");
  await app.waitUntil(() => loginState === "Enabled");
  expect(loginCalls).toContain(true);

  // Finish closes onboarding and persists bip.onboarding.v1 = "done".
  await app.press("id:onboarding-finish");
  await app.waitUntil(() => !app.windowIds().includes("onboarding"));
  expect(app.storage()[ONBOARDING_STORAGE_KEY]).toBe("done");
});

test("onboarding Skip persists completion and subsequent launches stay on the palette", async () => {
  const baseModules = {
    "bip-native": {
      "Bip.start": { values: { hotkeys: { "cmd+space": "bip.toggle" } }, sources: {}, bindings: [] },
      "Bip.login": () => "NotRegistered",
      "Bip.request": () => null,
      "Bip.clipboard": () => ({ enabled: false, running: false, always_allowed: false, bytes: 0 }),
    },
  };

  const first = await open("../App.tsx", {
    platform: "macos",
    modules: baseModules,
  });
  await first.waitFor("id:onboarding-skip");
  await first.press("id:onboarding-skip");
  await first.waitUntil(() => !first.windowIds().includes("onboarding"));
  expect(first.storage()[ONBOARDING_STORAGE_KEY]).toBe("done");

  const second = await open("../App.tsx", {
    platform: "macos",
    storage: { [ONBOARDING_STORAGE_KEY]: "done" },
    modules: baseModules,
  });
  await second.waitFor("Suggestions");
  expect(second.windowIds()).not.toContain("onboarding");
});

test("Settings → Permissions pane inspects status, re-grants access, refreshes, and re-opens Onboarding", async () => {
  const openedProviders: string[] = [];
  const refreshed: string[] = [];
  const clipOps: string[] = [];
  let axGranted = false;
  let clipRunning = false;
  let clipAlwaysAllowed = false;
  let loginChecks = 0;

  const state = () => ({
    values: { hotkeys: { "cmd+space": "bip.toggle" } },
    sources: {},
    bindings: [],
    needsAccessibility: !axGranted,
    screenAccess: false,
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    storage: { [ONBOARDING_STORAGE_KEY]: "done" },
    modules: {
      "bip-native": {
        "Bip.start": state(),
        "Bip.refresh": (reason: string) => {
          refreshed.push(reason);
          return state();
        },
        "Bip.login": () => {
          loginChecks += 1;
          return "Disabled";
        },
        "Bip.provider": (name: string) => {
          openedProviders.push(name);
        },
        "Bip.request": ({ method }: { method: string }) => {
          if (method === "accessibility.status") {
            return { granted: axGranted, settingsFront: true };
          }
          return null;
        },
        "Bip.clipboard": (action: string) => {
          clipOps.push(action);
          if (action === "enable") clipRunning = true;
          if (action === "disable") clipRunning = false;
          if (action === "request") clipAlwaysAllowed = true;
          if (action === "status") {
            return {
              enabled: clipRunning,
              consented: clipRunning,
              always_allowed: clipAlwaysAllowed,
              running: clipRunning,
              bytes: 0,
            };
          }
          return "";
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.waitFor("id:settings-permissions");
  await app.press("id:settings-permissions");
  await app.waitFor("id:permissions-pane");

  // Accessibility: Required -> Open Settings -> Allowed via live polling.
  expect(app.texts()).toContain("Required");
  await app.press("id:permissions-reveal-bip");
  await app.press("id:permissions-ax-open");
  axGranted = true;
  await app.waitFor("Allowed");

  // Screen Recording & System Audio open Settings.
  await app.press("id:permissions-screen-open");
  await app.press("id:permissions-audio-open");
  expect(openedProviders).toEqual(["reveal-bip", "accessibility", "screen-recording", "audio"]);

  // Clipboard toggle & pasteboard request.
  await app.press("id:permissions-clipboard-toggle");
  await app.waitUntil(() => clipRunning === true);
  await app.press("id:permissions-clipboard-request");
  await app.waitFor("Always Allow");
  expect(clipOps).toContain("enable");
  expect(clipOps).toContain("request");

  // Refresh Status calls refresh("config") and Bip.login().
  const beforeLoginChecks = loginChecks;
  await app.press("id:permissions-refresh");
  await app.waitUntil(() => refreshed.includes("config") && loginChecks > beforeLoginChecks);

  // Re-open Onboarding opens the Onboarding window.
  await app.press("id:permissions-reopen-onboarding");
  await app.waitFor("id:onboarding-title");
  expect(app.windowIds()).toContain("onboarding");
});

test("Start at login toggle is always visible across Enabled, Disabled, RequiresApproval, and Unavailable states", async () => {
  const cases = [
    { status: "Enabled", checked: "true", disabled: false, note: "Restart after a crash. Turning this off may quit Bip." },
    { status: "Disabled", checked: "false", disabled: false, note: "Restart after a crash. Turning this off may quit Bip." },
    { status: "RequiresApproval", checked: "true", disabled: false, note: "Allow Bip in System Settings → Login Items." },
    { status: "Unavailable", checked: "false", disabled: true, note: "Install Bip.app in ~/Applications to start at login." },
  ] as const;

  for (const c of cases) {
    let currentStatus: string = c.status;
    const toggled: boolean[] = [];

    const app = await open("../App.tsx", {
      platform: "macos",
      storage: { [ONBOARDING_STORAGE_KEY]: "done" },
      modules: {
        "bip-native": {
          "Bip.start": { values: { hotkeys: { "cmd+space": "bip.toggle" } }, sources: {}, bindings: [] },
          "Bip.login": (next?: boolean | null) => {
            if (typeof next === "boolean") {
              toggled.push(next);
              currentStatus = next ? "Enabled" : "Disabled";
            }
            return currentStatus;
          },
          "Bip.request": () => null,
        },
      },
    });

    await app.waitFor("Suggestions");
    await app.keyboard.press("mod+,");
    await app.waitFor("id:login");
    await app.waitFor(c.note);

    const a11y = app.accessibility("id:login");
    expect(a11y?.checked).toBe(c.checked);
    expect(a11y?.disabled).toBe(c.disabled);

    if (c.status === "Disabled") {
      await app.press("id:login");
      await app.waitUntil(() => toggled.length === 1 && toggled[0] === true);
    }
  }
});

test("Settings window restores and persists bip.settings.position and General exposes Software updates controls", async () => {
  const app = await open("../App.tsx", {
    platform: "macos",
    storage: {
      [ONBOARDING_STORAGE_KEY]: "done",
      [SETTINGS_POSITION_KEY]: JSON.stringify({ x: 120, y: 80 }),
    },
    modules: {
      "bip-native": {
        "Bip.start": { values: { hotkeys: { "cmd+space": "bip.toggle" } }, sources: {}, bindings: [] },
        "Bip.login": () => "Disabled",
        "Bip.request": () => null,
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.keyboard.press("mod+,");
  await app.waitFor("id:check-updates");
  expect(app.shows("id:login")).toBe(true);

  await app.press("id:settings-close");
  await app.waitUntil(() => !app.window("settings").state()?.visible);
  const stored = app.storage()[SETTINGS_POSITION_KEY];
  expect(parseSettingsPosition(stored)).not.toBeNull();
});

test("first-run onboarding opens when Bip.login returns NotFound (with Start at Login enabled) and shows live audioAccess status", async () => {
  const loginCalls: Array<boolean | undefined> = [];
  const appNotFound = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { values: {}, bindings: [], sources: {}, audioAccess: true },
        "Bip.login": (enabled?: boolean) => {
          loginCalls.push(enabled);
          return enabled ? "Enabled" : "NotFound";
        },
      },
    },
  });
  await appNotFound.waitFor("Welcome to Bip");
  expect(appNotFound.shows("id:onboarding-finish")).toBe(true);
  // Start at Login is enabled (registerable) on macOS NotFound pre-registration state
  expect(appNotFound.shows("Launch Bip automatically at login and recover after crashes.")).toBe(true);
  await appNotFound.press("id:onboarding-login");
  await appNotFound.waitUntil(() => loginCalls.includes(true));
  // System Audio Recording reflects live audioAccess: true -> Allowed chip and hides Open Settings
  expect(appNotFound.shows("id:onboarding-audio-status")).toBe(true);
  expect(appNotFound.shows("id:onboarding-grant-audio")).toBe(false);

  const appUnavailable = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { values: {}, bindings: [], sources: {} },
        "Bip.login": () => "Unavailable",
      },
    },
  });
  await appUnavailable.waitFor("id:palette");
  expect(appUnavailable.shows("Welcome to Bip")).toBe(false);
});
