import { describe, expect, test } from "nsh/test";
import { Bip } from "bip-native";
import { ONBOARDING_STORAGE_KEY } from "../src/onboarding/Onboarding";
import { advance, fastForward, find, findGone, openApp } from "./harness/app";
import { FIXED_NOW_SEC } from "./harness/clock";
import { makeProfile, mockPowerOff } from "./harness/fixtures";

const SEARCH_INPUT = "label:Search apps, files, or calculate…";

describe("Lifecycle, hotkeys, reopen, and onboarding flows", () => {
  test("shortcut registration conflicts surface in Palette and Settings, and Finder reopens Bip when dismissed", async () => {
    const conflict = "cmd+space: already in use by another app or system shortcut";
    const clipConflict = "cmd+shift+c: reserved by system";

    const app = await openApp({
      realKernel: true,
      bipNative: {
        "Bip.start": makeProfile({
          values: { hotkeys: { "cmd+space": "bip.toggle", "cmd+shift+c": "clipboard.history" } },
          bindings: [conflict, clipConflict],
          hotkeyConflicts: [
            { action: "bip.toggle", chord: "cmd+space", reason: "already in use by another app or system shortcut" },
            { action: "clipboard.history", chord: "cmd+shift+c", reason: "reserved by system" },
          ],
          shortcutError: conflict,
        }),
      },
    });

    await find(app, conflict);

    // Settings Hotkeys pane displays both conflicts
    await app.keyboard.press("mod+,");
    await find(app, "role:navigation[Settings navigation]");
    await app.press("role:navigation[Settings navigation] >> label:Hotkeys");
    await find(app, "role:alert[Shortcut registration conflict]");
    expect(app.texts()).toContain(conflict);
    expect(app.texts()).toContain(clipConflict);
    await app.window("settings").pressClose();

    // Dismissing palette keeps Bip running and Finder reopen restores it
    await app.keyboard.press("escape");
    expect(app.quit()).toBe(false);
    expect(app.window("main").state()?.visible).toBe(false);

    await app.reopen();
    expect(app.window("main").state()?.visible).toBe(true);
    await app.type(SEARCH_INPUT, "2 + 2");
    await find(app, "4");
  });

  test("custom hotkeys rebind in Settings, preserve covered palette past reopen_within, toggle apps silently, and open Clipboard preview", async () => {
    const hotkeys: Record<string, string> = {
      "cmd+space": "bip.toggle",
      "cmd+shift+c": "clipboard.history",
      "alt+1": "app:com.superlogical.rex",
    };
    const toggledApps: string[] = [];

    const currentProfile = () =>
      makeProfile({
        values: {
          launcher: { reopen_within: "30s" },
          clipboard: { enabled: true },
          hotkeys: { ...hotkeys },
        },
      });

    const app = await openApp({
      realKernel: true,
      host: {},
      bipNative: {
        "Bip.start": currentProfile,
        "Bip.edit": (_sec: string, key: string, value: string | null) => {
          if (value === null) delete hotkeys[key];
          else hotkeys[key] = value;
          return currentProfile();
        },
        "Bip.toggleApp": (id: string) => { toggledApps.push(id); },
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 2048 }
            : [{
                id: 1, kind: "text", preview: "Hello from clipboard preview", image: null, files: [],
                name: "", has_png: false, missing: false, pinned: false, copied_at: FIXED_NOW_SEC - 10, source: "Rex",
              }],
      },
    });

    await find(app, "Suggestions");
    await app.type(SEARCH_INPUT, "37 * 23");
    await find(app, "851");

    // Rebind bip.toggle from ⌘Space to ⌥Space in Settings
    await app.keyboard.press("mod+,");
    await find(app, "⌘Space");
    await app.press("⌘Space");
    await find(app, "⌘ Space");
    await app.press("⌘ Space");
    await find(app, "label:Recording shortcut. Press a key combination or Escape to cancel.");
    await app.host.send("hotkey-captured", "alt+space");
    expect(hotkeys["alt+space"]).toBe("bip.toggle");
    expect(hotkeys["cmd+space"]).toBeUndefined();

    await app.press("role:navigation[Settings navigation] >> label:General");
    await find(app, "⌥Space");

    // Covered palette stays open (does not reset) past reopen_within
    await fastForward(app, 45_000);
    expect(app.window("settings").state()?.focused).toBe(true);
    await Bip.request({ method: "run", id: "bip.toggle" });
    await advance(app, 20);
    expect(app.window("main").state()?.focused).toBe(true);
    expect(app.texts()).toContain("851");
    expect(app.window("settings").state()?.visible).toBe(true);
    await app.keyboard.press("1");
    expect(app.value(SEARCH_INPUT)).toBe("37 * 231");

    // Close Settings and dismiss main palette
    await app.window("settings").pressClose();
    await app.window("main").pressClose();
    expect(app.window("main").state()?.visible).toBe(false);

    // App hotkey toggles without flashing palette
    const appRow = Bip.search("").find(r => r.kind === "Application");
    const targetApp = appRow?.id ?? "com.apple.Safari";
    await Bip.request({ method: "run", id: `app:${targetApp}` });
    await advance(app, 20);
    expect(toggledApps).toEqual([targetApp]);
    expect(app.window("main").state()?.visible).toBe(false);

    // Past reopen_within, clipboard.history opens directly to preview without reset race
    await fastForward(app, 45_000);
    await Bip.request({ method: "run", id: "clipboard.history" });
    await find(app, "role:region[Clipboard preview]");
    expect(app.window("main").state()?.visible).toBe(true);
    expect(app.texts()).toContain("Hello from clipboard preview");

    // A repeated view shortcut restores typing after the close button took focus.
    await app.press("label:Close palette");
    await Bip.request({ method: "run", id: "clipboard.history" });
    await advance(app, 20);
    await app.keyboard.press("h");
    expect(app.value("label:Search clipboard")).toBe("h");
    await Bip.request({ method: "run", id: "bip.toggle" });
    await fastForward(app, 100);
    expect(app.window("main").state()?.visible).toBe(true);
    expect(app.shows("role:region[Clipboard preview]")).toBe(true);
  });

  test("first-run onboarding opens on fresh launch, polls accessibility, persists completion, supports Skip and Re-open, and respects login state", async () => {
    const hotkeys: Record<string, string> = {};
    const openedProviders: string[] = [];
    let axGranted = false;
    let clipRunning = false;
    let clipAlways = false;
    let loginState = "NotRegistered";

    const app = await openApp({
      bipNative: {
        "Bip.start": () => makeProfile({ values: { hotkeys: { ...hotkeys } }, needsAccessibility: !axGranted, screenAccess: false }),
        "Bip.refresh": () => makeProfile({ values: { hotkeys: { ...hotkeys } }, needsAccessibility: !axGranted, screenAccess: false }),
        "Bip.login": (enable?: boolean) => {
          if (typeof enable === "boolean") loginState = enable ? "Enabled" : "NotRegistered";
          return loginState;
        },
        "Bip.provider": (name: string) => { openedProviders.push(name); return null; },
        "Bip.request": (req: { method: string }) => {
          if (req.method === "accessibility.status") return { granted: axGranted, settingsFront: false };
          if (req.method === "power.status") return mockPowerOff();
          return null;
        },
        "Bip.clipboard": (action: string) => {
          if (action === "enable") clipRunning = true;
          if (action === "request") clipAlways = true;
          return { enabled: clipRunning, consented: clipRunning, always_allowed: clipAlways, running: clipRunning, warning: null, bytes: 0 };
        },
        "Bip.edit": (_sec: string, key: string, value: string) => {
          hotkeys[key] = value;
          return makeProfile({ values: { hotkeys: { ...hotkeys } }, needsAccessibility: !axGranted, screenAccess: false });
        },
      },
    });

    await find(app, "Welcome to Bip");
    expect(app.windowIds()).toContain("onboarding");
    for (const card of [
      "Global Shortcut",
      "Accessibility (Full Control)",
      "Screen Recording",
      "System Audio Recording",
      "Clipboard History",
      "Start at Login",
    ]) {
      expect(app.shows(`role:region[${card}]`)).toBe(true);
    }

    // 1-click shortcut bind
    await app.press("label:Use ⌘Space");
    expect(hotkeys["cmd+space"]).toBe("bip.toggle");

    // Accessibility reveal + grant + deterministic poll
    expect(app.shows("role:region[Accessibility (Full Control)] >> text:Allowed")).toBe(false);
    await app.press("Show Bip in Finder");
    await app.press("label:Open Settings Accessibility");
    axGranted = true;
    await fastForward(app, 1100);
    await find(app, "role:region[Accessibility (Full Control)] >> text:Allowed");

    // Screen Recording & System Audio
    await app.press("label:Open Settings Screen Recording");
    await app.press("label:Open Settings System Audio");
    expect(openedProviders).toEqual(["reveal-bip", "accessibility", "screen-recording", "audio"]);

    // Clipboard enable + pasteboard request
    await app.press("role:region[Clipboard History] >> label:Clipboard History");
    expect(clipRunning).toBe(true);
    await app.press("Request Pasteboard Access");
    await find(app, "Pasteboard access is set to Always Allow.");
    expect(app.shows("Request Pasteboard Access")).toBe(false);

    // Start at Login
    await app.press("role:region[Start at Login] >> label:Start at Login");
    expect(loginState).toBe("Enabled");

    // Finish closes onboarding and persists completion
    await app.press("Finish");
    await findGone(app, "Welcome to Bip");
    expect(app.windowIds()).not.toContain("onboarding");
    expect(app.storage()[ONBOARDING_STORAGE_KEY]).toBe("done");

    // Re-open Onboarding from Settings → Permissions
    await app.keyboard.press("mod+,");
    await find(app, "role:navigation[Settings navigation]");
    await app.press("role:navigation[Settings navigation] >> label:Permissions");
    await app.press("Reopen Setup…");
    await find(app, "Welcome to Bip");
    expect(app.windowIds()).toContain("onboarding");

    // Skip persists completion and subsequent launch stays on palette
    const skipApp = await openApp({
      bipNative: {
        "Bip.start": makeProfile({ values: { hotkeys: { "cmd+space": "bip.toggle" } } }),
        "Bip.login": () => "NotRegistered",
      },
    });
    await find(skipApp, "Skip for now");
    await skipApp.press("Skip for now");
    await findGone(skipApp, "Welcome to Bip");
    expect(skipApp.storage()[ONBOARDING_STORAGE_KEY]).toBe("done");

    const secondLaunch = await openApp({
      storage: { [ONBOARDING_STORAGE_KEY]: "done" },
      bipNative: { "Bip.login": () => "NotRegistered" },
    });
    await find(secondLaunch, "Suggestions");
    expect(secondLaunch.windowIds()).not.toContain("onboarding");

    // NotFound login state opens onboarding with live audioAccess: true; Unavailable skips it
    let enabledFromNotFound = false;
    const notFoundApp = await openApp({
      bipNative: {
        "Bip.start": makeProfile({ audioAccess: true }),
        "Bip.login": (enable?: boolean) => {
          if (enable === true) { enabledFromNotFound = true; return "Enabled"; }
          return "NotFound";
        },
      },
    });
    await find(notFoundApp, "Welcome to Bip");
    expect(notFoundApp.texts()).toContain("Launch Bip automatically at login and recover after crashes.");
    expect(notFoundApp.shows("role:region[System Audio Recording] >> Open Settings")).toBe(false);
    expect(notFoundApp.shows("role:region[System Audio Recording] >> text:Allowed")).toBe(true);
    await notFoundApp.press("role:region[Start at Login] >> label:Start at Login");
    expect(enabledFromNotFound).toBe(true);

    const unavailableApp = await openApp({
      bipNative: { "Bip.login": () => "Unavailable" },
    });
    await find(unavailableApp, SEARCH_INPUT);
    expect(unavailableApp.texts()).not.toContain("Welcome to Bip");
  });
});
