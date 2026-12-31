import { describe, expect, test } from "nsh/test";
import { advance, find, findGone, openHarness } from "./harness/app";
import { FIXED_NOW_SEC } from "./harness/clock";

describe("Clipboard History component", () => {
  test("clean header dropdown, split view with icons/pin, 3-row metadata footer, color preview, help popover, and icon-driven ⌘K", async () => {
    const clipboardCalls: Array<{ action: string; id: number; query: string; kind: string }> = [];
    const entries = [
      {
        id: 1, kind: "text", preview: "ssh prod-box --tmux", image: null, files: [],
        name: "", has_png: false, missing: false, pinned: true,
        copied_at: FIXED_NOW_SEC - 120, source: "com.superlogical.rex",
      },
      {
        id: 2, kind: "color", preview: "#E85D3F", image: null, files: [],
        name: "", has_png: false, missing: false, pinned: false,
        copied_at: FIXED_NOW_SEC - 300, source: "com.figma.Desktop",
      },
      {
        id: 3, kind: "link", preview: "https://example.com/docs", image: null, files: [],
        name: "", has_png: false, missing: false, pinned: false,
        copied_at: FIXED_NOW_SEC - 600, source: "com.helium.Browser",
      },
      {
        id: 4, kind: "files", preview: "", image: null, files: ["/tmp/a.md", "/tmp/b.md"],
        name: "", has_png: false, missing: false, pinned: false,
        copied_at: FIXED_NOW_SEC - 900, source: "com.apple.finder",
      },
      {
        id: 5, kind: "files", preview: "", image: null, files: ["/tmp/gone.png"],
        name: "gone.png", has_png: false, missing: true, pinned: false,
        copied_at: FIXED_NOW_SEC - 1200, source: "com.apple.finder",
      },
    ];

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 476,
      storage: { "harness.tab": "clipboard" },
      bipNative: {
        "Bip.clipboard": (action: string, id: number, query: string, kind: string) => {
          clipboardCalls.push({ action, id, query, kind });
          if (action === "status") {
            return { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 4096 };
          }
          if (action === "copy") return "Copied";
          if (action === "paste") return "";
          if (action === "search") {
            return entries.filter(e =>
              (!kind || e.kind === kind)
              && (!query || e.preview.toLowerCase().includes(query.toLowerCase())),
            );
          }
          return null;
        },
      },
    });

    await find(app, "role:region[Clipboard preview]");
    expect(app.shows("label:Back")).toBe(true);
    expect(app.shows("label:Filter by type")).toBe(true);
    expect(app.texts()).toContain("All Types");
    for (const forbidden of ["⌘P", "•", "○"]) {
      expect(app.texts()).not.toContain(forbidden);
    }

    // Split list icons & pin badge + 3-row metadata footer
    expect(app.shows("label:text kind icon")).toBe(true);
    expect(app.shows("label:Pinned")).toBe(true);
    expect(app.shows("label:Color kind swatch")).toBe(true);
    const metaTexts = app.texts("role:region[Clipboard metadata]");
    expect(metaTexts.join(" ")).toContain("Source");
    expect(metaTexts.join(" ")).toContain("Format");
    expect(metaTexts.join(" ")).toContain("Copied");
    expect(metaTexts.join(" ")).toContain("Rex");
    expect(metaTexts.join(" ")).toContain("Plain Text · 19 chars");

    const pasteIds = () => clipboardCalls.filter(c => c.action === "paste").map(c => c.id);

    // Single-clicking selects without pasting; a slow second click still does not paste
    await app.press("#E85D3F");
    await find(app, "label:Color swatch #E85D3F");
    expect(pasteIds()).toEqual([]);

    await advance(app, 500);
    await app.press("#E85D3F");
    expect(pasteIds()).toEqual([]);

    // Clicking a different row quickly does not trigger a double-click paste
    await advance(app, 100);
    await app.press("text:https://example.com/docs");
    expect(pasteIds()).toEqual([]);

    // Double-clicking an entry pastes it once (and a rapid third click does not paste again)
    await advance(app, 100);
    await app.press("text:https://example.com/docs");
    expect(pasteIds()).toEqual([3]);
    await advance(app, 100);
    await app.press("text:https://example.com/docs");
    expect(pasteIds()).toEqual([3]);

    // Double-clicking a missing entry does not paste
    await app.press("gone.png");
    await advance(app, 100);
    await app.press("gone.png");
    expect(pasteIds()).toEqual([3]);

    // Selecting then pressing Enter pastes while preview stays mounted
    await app.type("label:Search clipboard", "E85D");
    await findGone(app, "gone.png");
    await app.press("#E85D3F");
    await find(app, "label:Color swatch #E85D3F");
    await app.keyboard.press("enter");
    expect(pasteIds()).toEqual([3, 2]);
    await find(app, "gone.png");
    expect(app.shows("role:region[Clipboard preview]")).toBe(true);

    await app.type("label:Search clipboard", "docs");
    await findGone(app, "gone.png");
    await app.keyboard.press("mod+enter");
    expect(clipboardCalls.some(c => c.action === "copy" && c.id === 3)).toBe(true);
    await find(app, "gone.png");

    // Help popover
    await app.press("label:Keyboard shortcuts");
    await find(app, "role:region[Keyboard Shortcuts]");
    await app.press("label:Close shortcuts");
    await findGone(app, "role:region[Keyboard Shortcuts]");

    // Type filter dropdown
    await app.press("label:Filter by type");
    await app.press("Colors");
    await find(app, "label:Color swatch #E85D3F");
    expect(clipboardCalls.some(c => c.action === "search" && c.kind === "color")).toBe(true);
    expect(app.texts()).toContain("Figma");
    expect(app.texts()).toContain("Color");

    // ⌘K ActionPanel: icons, no inline shortcut badges, destructive Delete last & distinctly colored
    await app.keyboard.press("mod+k");
    await find(app, "label:Actions");
    expect(app.shows("label:Paste icon")).toBe(true);
    expect(app.shows("label:Copy icon")).toBe(true);
    expect(app.shows("label:Delete icon")).toBe(true);
    expect(app.texts()).not.toContain("⌃X");
    expect(app.texts()).not.toContain("⌘E");

    const copyY = app.layout("label:Actions >> text:Copy >> nth=0")!.y;
    const deleteY = app.layout("label:Actions >> text:Delete >> nth=0")!.y;
    expect(copyY).toBeLessThan(deleteY);
    const copyColor = app.spanStyle("label:Actions >> text:Copy >> nth=0").color;
    const deleteColor = app.spanStyle("label:Actions >> text:Delete >> nth=0").color;
    expect(deleteColor).toBeTruthy();
    expect(deleteColor).not.toBe(copyColor);
  });
});

describe("Volume Mixer component", () => {
  test("Master card at top, 100%/200% boost slider, output dropdown, Discord opt-in dialog, DAW note, and Escape layering", async () => {
    const audioCalls: Array<{ action: string; id: string; value: number }> = [];
    const edits: Array<{ section: string; key: string; value: unknown }> = [];
    let discordAllowed = false;

    const snapshot = () => ({
      outputs: [
        { id: 1, name: "MacBook Pro Speakers", bluetooth: false },
        { id: 2, name: "Studio Display", bluetooth: false },
      ],
      selected: 1,
      volume: 62,
      can_set_volume: true,
      muted: false,
      can_mute: true,
      warning: null,
      apps: [
        { id: "spotify", name: "Spotify", playing: true, volume: 130, muted: false, tapped: true, can_mix: true, warning: null },
        { id: "helium", name: "Helium", playing: true, volume: 85, muted: false, tapped: true, can_mix: true, warning: null },
        discordAllowed
          ? { id: "discord", name: "Discord", playing: true, volume: 100, muted: false, tapped: true, can_mix: true, warning: null, bundle: "com.hnc.Discord" }
          : { id: "discord", name: "Discord", playing: true, volume: 100, muted: false, tapped: false, can_mix: false, excluded: true, optInAvailable: true, bundle: "com.hnc.Discord", warning: null },
        { id: "logic", name: "Logic Pro", playing: false, volume: 100, muted: false, tapped: false, can_mix: false, excluded: true, optInAvailable: false, warning: "Excluded to protect pro audio" },
      ],
    });

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 476,
      colorScheme: "dark",
      storage: { "harness.tab": "mixer" },
      bipNative: {
        "Bip.audio": (action: string, id: string, value: number) => {
          audioCalls.push({ action, id, value });
          return snapshot();
        },
        "Bip.edit": (section: string, key: string, value: unknown) => {
          edits.push({ section, key, value });
          if (section === "mixer" && key === "allow_excluded") {
            discordAllowed = Array.isArray(value) && value.includes("com.hnc.Discord");
          }
          return { files: false, sites: {}, currency: "USD", bindings: [], sources: {}, values: { mixer: { allow_excluded: value } } };
        },
      },
    });

    await find(app, "role:region[Master volume]");
    expect(app.shows("label:Back")).toBe(true);
    expect(app.shows("label:Output device")).toBe(true);
    expect(app.shows("label:Keyboard shortcuts")).toBe(true);
    for (const expected of ["Volume Mixer", "Master", "62%", "100%", "200%", "130%", "85%"]) {
      expect(app.texts()).toContain(expected);
    }
    for (const forbidden of ["Pause on unplug", "Playing ·", "APPLICATIONS", "LEVEL", "•", "○"]) {
      expect(app.texts().some(t => t.includes(forbidden))).toBe(false);
    }

    // Master sits above Spotify
    const masterY = app.layout("role:region[Master volume]")!.y;
    const spotifyY = app.layout("role:region[Spotify volume]")!.y;
    expect(masterY).toBeLessThan(spotifyY);
    expect(app.layout("label:Master volume value")!.x).toBe(app.layout("label:Spotify volume value")!.x);

    // Boost styling distinct from normal
    const boostColor = app.spanStyle("label:Spotify volume value >> text:130%").color;
    const normalColor = app.spanStyle("label:Helium volume value >> text:85%").color;
    expect(boostColor).toBeTruthy();
    expect(boostColor).not.toBe(normalColor);

    // 100% scale label aligns horizontally with Spotify's 100% notch
    const scale100 = app.layout("label:100% scale mark")!;
    const spotifyNotch = app.layout("label:Spotify volume 100% mark")!;
    expect(Math.abs((scale100.x + scale100.width / 2) - (spotifyNotch.x + spotifyNotch.width / 2))).toBeLessThanOrEqual(4);

    // Hard-excluded DAW has no Enable Mixing button
    expect(app.texts()).toContain("Logic Pro");
    expect(app.shows("label:Enable Mixing Logic Pro")).toBe(false);

    // Opt-in Discord dialog flow
    await app.press("label:Enable Mixing Discord");
    await find(app, "role:dialog[Enable mixing for Discord?]");
    const heading = app.layout("role:dialog[Enable mixing for Discord?] >> text:Enable mixing for Discord?")!;
    expect(Math.abs(heading.x + heading.width / 2 - 748 / 2)).toBeLessThan(1);
    await app.press("role:dialog[Enable mixing for Discord?] >> Enable Mixing");
    await find(app, "label:Discord volume value");
    expect(edits).toContainEqual({ section: "mixer", key: "allow_excluded", value: ["com.hnc.Discord"] });

    // Output switching
    await app.press("label:Output device");
    await app.press("Studio Display");
    expect(audioCalls.some(c => c.action === "output" && c.id === "2")).toBe(true);

    // Escape closes help popover before leaving mixer
    await app.press("label:Keyboard shortcuts");
    await find(app, "role:region[Keyboard Shortcuts]");
    await app.keyboard.press("escape");
    await findGone(app, "role:region[Keyboard Shortcuts]");
    expect(app.texts("label:Harness event")).toEqual([]);

    await app.keyboard.press("escape");
    expect(app.texts("label:Harness event")).toEqual(["mixer:back"]);
  });

  test("Reset to 100%, Bluetooth disabled dimming, and empty-output Audio Privacy prompt", async () => {
    const audioCalls: Array<{ action: string; id: string; value: number }> = [];
    const providers: string[] = [];
    let mode: "wired" | "bluetooth" | "empty" = "wired";
    let spotifyVol = 140;
    let spotifyTapped = true;

    const currentSnapshot = () => {
      if (mode === "empty") {
        return {
          outputs: [],
          selected: null,
          volume: null,
          can_set_volume: false,
          muted: null,
          can_mute: false,
          warning: "System Audio Recording is not confirmed for this build",
          apps: [],
        };
      }
      const isBt = mode === "bluetooth";
      return {
        outputs: [
          { id: 1, name: "MacBook Pro Speakers", bluetooth: false },
          { id: 3, name: "AirPods Pro", bluetooth: true },
        ],
        selected: isBt ? 3 : 1,
        volume: 70,
        can_set_volume: true,
        muted: false,
        can_mute: true,
        warning: null,
        apps: [
          {
            id: "spotify",
            name: "Spotify",
            playing: true,
            volume: spotifyVol,
            muted: false,
            tapped: !isBt && spotifyTapped,
            can_mix: !isBt,
            warning: isBt ? "Bluetooth mixing awaits the latency trial" : null,
          },
        ],
      };
    };

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 476,
      colorScheme: "dark",
      storage: { "harness.tab": "mixer" },
      bipNative: {
        "Bip.audio": (action: string, id: string, value: number) => {
          audioCalls.push({ action, id, value });
          if (action === "reset" && id === "spotify") {
            spotifyVol = 100;
            spotifyTapped = false;
          }
          if (action === "output" && id === "3") mode = "bluetooth";
          return currentSnapshot();
        },
        "Bip.provider": (name: string) => {
          providers.push(name);
          return null;
        },
      },
    });

    await find(app, "140%");
    const wiredScaleColor = app.spanStyle("label:200% scale mark >> text:200%").color;
    await app.press("label:Reset Spotify volume");
    await findGone(app, "label:Reset Spotify volume");
    expect(app.texts("label:Spotify volume value")).toEqual(["100%"]);
    expect(audioCalls.some(c => c.action === "reset" && c.id === "spotify")).toBe(true);

    // Switch to Bluetooth output
    await app.press("label:Output device");
    await app.press("AirPods Pro · Bluetooth");
    await find(app, "Bluetooth mixing awaits the latency trial");
    const btScaleColor = app.spanStyle("label:200% scale mark >> text:200%").color;
    expect(btScaleColor).not.toBe(wiredScaleColor);

    // Empty outputs + Audio Privacy prompt (remount via tab switch)
    mode = "empty";
    await app.press("Tab Clipboard");
    await app.press("Tab Mixer");
    await find(app, "Audio Privacy…");
    expect(app.texts()).toContain("No outputs");
    expect(app.texts()).toContain("Volume unavailable");
    await app.press("Audio Privacy…");
    expect(providers).toEqual(["audio"]);
  });
});

describe("Cleaning Mode component", () => {
  test("pure-black overlay with keyboard icon, 5 progress dots, compact corner mode, and Unlock", async () => {
    let stopped = false;
    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 476,
      storage: { "harness.tab": "cleaning" },
      bipNative: {
        "Bip.cleaning": (action: string) => {
          if (action === "stop") {
            stopped = true;
            return { active: false, progress: 0, warning: null };
          }
          return { active: !stopped, progress: 2, warning: null };
        },
      },
    });

    await advance(app, 150);
    expect(app.windowIds().some(w => w.startsWith("cleaning-"))).toBe(true);
    expect(app.shows("role:region[Cleaning overlay]")).toBe(true);
    expect(app.shows("label:Keyboard locked icon")).toBe(true);
    expect(app.shows("label:2 of 5 Escape presses")).toBe(true);
    expect(app.texts()).toContain("Keyboard Locked");
    expect(app.texts()).toContain("Esc × 5");
    expect(app.texts()).toContain("Unlock");
    expect(app.texts().some(t => t.includes("Press Escape five times"))).toBe(false);

    // Compact corner mode
    await app.press("label:Keep screen visible");
    await find(app, "role:region[Cleaning compact bar]");
    expect(app.shows("label:Keyboard locked icon")).toBe(true);
    expect(app.shows("label:Unlock")).toBe(true);

    // Unlock releases cleaning mode
    await app.press("label:Unlock");
    expect(stopped).toBe(true);
    expect(app.texts("label:Harness event")).toEqual(["cleaning:closed"]);
  });

  test("fails open cleanly on Secure Input rejection, mid-session tap disable, failed stop retry, and unmount", async () => {
    let scenario: "secure-input" | "mid-disable" | "stop-fail" | "unmount" = "secure-input";
    let statusPolls = 0;
    let stopCalls = 0;
    let stopShouldSucceed = false;

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 476,
      storage: { "harness.tab": "cleaning" },
      bipNative: {
        "Bip.cleaning": (action: string) => {
          if (action === "stop") {
            stopCalls++;
            if (scenario === "stop-fail" && !stopShouldSucceed) {
              return { active: true, progress: 0, warning: null };
            }
            return { active: false, progress: 0, warning: null };
          }
          if (action === "start") {
            statusPolls = 0;
            if (scenario === "secure-input") {
              throw new Error("Cleaning mode is unavailable while Secure Input is on");
            }
            return { active: true, progress: 0, warning: null };
          }
          statusPolls++;
          if (scenario === "mid-disable" && statusPolls >= 1) {
            return { active: false, progress: 0, warning: "macOS disabled the cleaning input guard" };
          }
          return { active: true, progress: 0, warning: null };
        },
      },
    });

    // 1. Secure Input rejection fails open immediately with clean message
    await advance(app, 150);
    await find(app, "text:cleaning:closed:Cleaning mode is unavailable while Secure Input is on");
    expect(stopCalls).toBeGreaterThanOrEqual(1);

    // 2. Mid-session tap disable closes automatically on poll
    scenario = "mid-disable";
    await app.press("Tab Cleaning");
    await advance(app, 350);
    expect(app.texts("label:Harness event")).toEqual([
      "cleaning:closed:macOS disabled the cleaning input guard",
    ]);

    // 3. Failed stop stays open with error, still toggles compact/full, and retries cleanly
    scenario = "stop-fail";
    stopShouldSucceed = false;
    await app.press("Tab Cleaning");
    await advance(app, 150);
    await find(app, "role:region[Cleaning overlay]");
    await app.press("label:Unlock");
    await find(app, "The keyboard is still locked");

    await app.press("label:Keep screen visible");
    await find(app, "role:region[Cleaning compact bar]");
    await app.press("label:Black out screens");
    await find(app, "role:region[Cleaning overlay]");

    stopShouldSucceed = true;
    await app.press("label:Unlock");
    expect(app.texts("label:Harness event")).toEqual(["cleaning:closed"]);

    // 4. Unmounting Cleaning fails open by calling Bip.cleaning("stop")
    scenario = "unmount";
    await app.press("Tab Cleaning");
    await advance(app, 150);
    await find(app, "role:region[Cleaning overlay]");
    const stopsBeforeUnmount = stopCalls;
    await app.press("Tab Clipboard");
    expect(stopCalls).toBeGreaterThan(stopsBeforeUnmount);
  });
});
