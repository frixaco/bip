import { expect, open, test } from "nsh/test";
import { speakerIcon } from "../src/features/mixer";

test("Clipboard History (C2): clean header dropdown, split view with icons/pin, 3-row metadata footer, color preview, ? help, and icon-driven ⌘K", async () => {
  const now = Math.floor(Date.now() / 1000);
  const allEntries = [
    {
      id: 1,
      kind: "text",
      name: "",
      preview: "ssh prod-box --tmux",
      image: null,
      files: [],
      has_png: false,
      missing: false,
      pinned: true,
      copied_at: now - 120,
      source: "Rex",
    },
    {
      id: 2,
      kind: "color",
      name: "",
      preview: "#E85D3F",
      image: null,
      files: [],
      has_png: false,
      missing: false,
      pinned: false,
      copied_at: now - 540,
      source: "Figma",
    },
    {
      id: 3,
      kind: "link",
      name: "",
      preview: "https://github.com/frixaco/bip",
      image: null,
      files: [],
      has_png: false,
      missing: false,
      pinned: false,
      copied_at: now - 1440,
      source: "Helium",
    },
    {
      id: 4,
      kind: "files",
      name: "",
      preview: "",
      image: null,
      files: ["/Users/frixa/docs/DESIGN.md", "/Users/frixa/docs/TODO.md"],
      has_png: false,
      missing: false,
      pinned: false,
      copied_at: now - 3600,
      source: "Finder",
    },
  ];
  const calls: Array<{ action: string; id: number; query: string; kind: string }> = [];

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 476,
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string, id: number, query: string, kind: string) => {
          calls.push({ action, id, query, kind });
          if (action === "status") {
            return { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 1024 };
          }
          if (action === "search") {
            return allEntries.filter(e =>
              (!kind || e.kind === kind) &&
              (!query || e.preview.toLowerCase().includes(query.toLowerCase())),
            );
          }
          return "";
        },
      },
    },
  });

  await app.waitFor("id:history-preview");

  // Clean search header: BackButton + Dropdown showing "All Types", NO ⌘P badge, NO footer bar
  expect(app.shows("id:history-back")).toBe(true);
  expect(app.shows("id:history-filter")).toBe(true);
  expect(app.texts()).toContain("All Types");
  expect(app.texts().some(t => t.includes("⌘P"))).toBe(false);
  expect(app.shows("id:primary")).toBe(false);
  expect(app.shows("id:actions")).toBe(false);
  expect(app.texts().includes("•")).toBe(false);
  expect(app.texts().includes("○")).toBe(false);

  // Left list shows kind icons and pin icon for pinned entry
  expect(app.shows("id:history-kind-1")).toBe(true);
  expect(app.shows("id:history-pin-1")).toBe(true);
  expect(app.shows("id:history-kind-2")).toBe(true);
  expect(app.shows("id:history-pin-2")).toBe(false);

  // Right preview shows 3-row metadata footer (Source, Format, Copied)
  expect(app.shows("id:history-meta")).toBe(true);
  expect(app.texts()).toContain("Source");
  expect(app.texts()).toContain("Format");
  expect(app.texts()).toContain("Copied");
  expect(app.texts()).toContain("Rex");
  expect(app.texts()).toContain("Plain Text · 19 chars");

  // HelpButton (?) opens shortcuts popover
  expect(app.shows("id:history-help")).toBe(true);
  await app.press("id:history-help");
  await app.waitFor("id:shortcuts-popover");
  await app.press("id:shortcuts-close");
  await app.waitUntil(() => !app.shows("id:shortcuts-popover"));

  // Dropdown type filter filters to Colors and shows color swatch preview
  await app.press("id:history-filter");
  await app.waitFor("Colors");
  await app.press("Colors");
  await app.waitFor("id:history-color-swatch");
  expect(app.texts()).toContain("Figma");
  expect(app.texts()).toContain("Color");
  expect(calls.some(c => c.action === "search" && c.kind === "color")).toBe(true);

  // ⌘K opens icon-driven ActionPanel without inline shortcuts and destructive Delete at bottom in red
  await app.keyboard.press("mod+k");
  await app.waitFor("id:action-panel");
  expect(app.shows("id:action-icon-paste")).toBe(true);
  expect(app.shows("id:action-icon-copy")).toBe(true);
  expect(app.shows("id:action-icon-delete")).toBe(true);
  expect(app.texts()).not.toContain("⌃X");
  expect(app.texts()).not.toContain("⌘E");
  const copyY = app.layout("id:action-label-copy")!.y;
  const deleteY = app.layout("id:action-label-delete")!.y;
  expect(copyY).toBeLessThan(deleteY);
  expect(app.spanStyle("id:action-label-delete >> text:Delete").color).toBe("#dc2626ff");
});

test("Emoji Picker: V5 skin-tone dropdown, category chips, rounded grid, ? help, and no footer bar", async () => {
  const written: Array<{ text: string; paste: boolean }> = [];
  const sampleEmoji = [
    { id: "emoji:👍", label: "thumbs up", kind: "Emoji", group: "Pinned", actions: ["paste"], target: "👍" },
    { id: "emoji:🐱", label: "cat face", kind: "Emoji", group: "Emoji", actions: ["paste"], target: "🐱" },
  ];

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 476,
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Bip.emoji": (q: string) =>
          q === "animals" ? [sampleEmoji[1]] : sampleEmoji,
        "Bip.write": (text: string, paste: boolean) => {
          written.push({ text, paste });
          return "";
        },
      },
    },
  });

  await app.press("id:tab-emoji");
  await app.waitFor("id:emoji:👍");

  expect(app.shows("id:emoji-back")).toBe(true);
  expect(app.shows("id:emoji-tone-picker")).toBe(true);
  expect(app.shows("id:emoji-sections")).toBe(true);
  expect(app.shows("id:emoji-pinned-badge")).toBe(true);
  expect(app.shows("id:emoji-help")).toBe(true);
  expect(app.shows("id:primary")).toBe(false);
  expect(app.shows("id:actions")).toBe(false);
  expect(app.texts().includes("•")).toBe(false);

  // Pick Medium skin tone via header dropdown and paste 👍 -> pastes 👍🏽
  await app.press("id:emoji-tone-picker");
  await app.waitFor("Medium");
  await app.press("Medium");
  await app.press("id:emoji:👍");
  await app.waitUntil(() => written.length === 1);
  expect(written[0]).toEqual({ text: "👍🏽", paste: true });

  // Category chip filters query
  await app.press("id:emoji-cat-animals");
  await app.waitUntil(() => app.value("id:emoji") === "animals");
  expect(app.shows("id:emoji:🐱")).toBe(true);
});

test("Volume Mixer (C3 + M4-31b): Master card at top, 100%/200% boost slider, output dropdown, Discord opt-in dialog, and hard-excluded DAW note", async () => {
  const edits: Array<{ section: string; key: string; value: unknown }> = [];
  const audioCalls: Array<{ action: string; id: string; value: number }> = [];
  let discordAllowed = false;

  const makeSnapshot = () => ({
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
      {
        id: "spotify",
        name: "Spotify",
        bundle: "com.spotify.client",
        playing: true,
        volume: 130,
        muted: false,
        tapped: true,
        can_mix: true,
        excluded: false,
        optInAvailable: false,
        warning: null,
      },
      {
        id: "helium",
        name: "Helium",
        bundle: "com.helium.browser",
        playing: true,
        volume: 85,
        muted: false,
        tapped: true,
        can_mix: true,
        excluded: false,
        optInAvailable: false,
        warning: null,
      },
      {
        id: "discord",
        name: "Discord",
        bundle: "com.hnc.Discord",
        playing: true,
        volume: 100,
        muted: false,
        tapped: false,
        can_mix: discordAllowed,
        excluded: !discordAllowed,
        optInAvailable: !discordAllowed,
        warning: discordAllowed ? null : "Excluded by default to protect call audio; enable in Mixer settings to opt in",
      },
      {
        id: "logic",
        name: "Logic Pro",
        bundle: "com.apple.logic10",
        playing: true,
        volume: 100,
        muted: false,
        tapped: false,
        can_mix: false,
        excluded: true,
        optInAvailable: false,
        warning: "This app or audio route is not supported for mixing",
      },
    ],
  });

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    colorScheme: "dark",
    width: 748,
    height: 476,
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Bip.audio": (action: string, id: string, value: number) => {
          audioCalls.push({ action, id, value });
          return makeSnapshot();
        },
        "Bip.edit": (section: string, key: string, value: unknown) => {
          edits.push({ section, key, value });
          if (section === "mixer" && key === "allow_excluded" && Array.isArray(value) && value.includes("com.hnc.Discord")) {
            discordAllowed = true;
          }
          return { values: { mixer: { allow_excluded: value } }, sources: {}, bindings: [] };
        },
      },
    },
  });

  await app.press("id:tab-mixer");
  await app.waitFor("id:mixer-master");

  // Clean V5 header, Master card at top, scale markers, NO noisy labels or decorative dots
  expect(app.shows("id:mixer-back")).toBe(true);
  expect(app.shows("id:mixer-output")).toBe(true);
  expect(app.shows("id:mixer-help")).toBe(true);
  expect(app.shows("id:mixer-scale")).toBe(true);
  const texts = app.texts();
  expect(texts).toContain("Volume Mixer");
  expect(texts).toContain("Master");
  expect(texts).toContain("62%");
  expect(texts).toContain("100%");
  expect(texts).toContain("200%");
  expect(texts).toContain("130%");
  expect(texts).toContain("85%");
  expect(texts.some(t => t.includes("Pause on unplug"))).toBe(false);
  expect(texts.some(t => t.includes("Playing ·"))).toBe(false);
  expect(texts).not.toContain("APPLICATIONS");
  expect(texts).not.toContain("LEVEL");
  expect(texts).not.toContain("•");
  expect(texts).not.toContain("○");

  // Master card is above app rows
  const masterY = app.layout("id:mixer-master")!.y;
  const spotifyY = app.layout("id:mixer-row-spotify")!.y;
  expect(masterY).toBeLessThan(spotifyY);

  // Boosted app (130%) uses dark amber primary token, normal app (85%) does not
  expect(app.spanStyle("id:mixer-volume-app-spotify-value >> text:130%").color).toBe("#f59e0bff");
  expect(app.spanStyle("id:mixer-volume-app-helium-value >> text:85%").color).not.toBe("#f59e0bff");

  // Hard-excluded DAW shows muted note with NO opt-in button
  expect(app.shows("id:mixer-excluded-logic")).toBe(true);
  expect(app.shows("id:mixer-enable-logic")).toBe(false);

  // Opt-in excluded Discord shows compact row + explicit "Enable Mixing" button -> confirmation dialog -> Bip.edit
  expect(app.shows("id:mixer-optin-discord")).toBe(true);
  expect(app.shows("id:mixer-enable-discord")).toBe(true);
  await app.press("id:mixer-enable-discord");
  await app.waitFor("id:mixer-optin-dialog");
  await app.press("id:mixer-optin-confirm");
  await app.waitUntil(() => !app.shows("id:mixer-optin-discord"));
  expect(edits).toEqual([{ section: "mixer", key: "allow_excluded", value: ["com.hnc.Discord"] }]);
  expect(app.shows("id:mixer-volume-app-discord")).toBe(true);

  // Switching output device sends "output" action
  await app.press("id:mixer-output");
  await app.waitFor("Studio Display");
  await app.press("Studio Display");
  await app.waitUntil(() => audioCalls.some(c => c.action === "output" && c.id === "2"));

  // Scale 100% label aligns cleanly over the 100% notch on app sliders
  const scale100 = app.layout("id:mixer-scale-100")!;
  const notch = app.layout("id:mixer-volume-app-spotify-notch")!;
  expect(Math.abs((scale100.x + scale100.width / 2) - (notch.x + notch.width / 2))).toBeLessThanOrEqual(4);

  // Help popover (?) closes on Escape WITHOUT navigating back; second Escape navigates back
  await app.press("id:mixer-help");
  await app.waitFor("id:shortcuts-popover");
  await app.keyboard.press("Escape");
  await app.waitUntil(() => !app.shows("id:shortcuts-popover"));
  expect(app.texts()).not.toContain("mixer:back");
  await app.keyboard.press("Escape");
  await app.waitFor("text:mixer:back");
});

test("Volume Mixer (C3): speakerIcon states, Reset to 100%, Bluetooth disabled state, and empty-output / Audio Privacy prompt", async () => {
  // 1. Consistent speakerIcon across muted, 0%, 1-100%, and 101-200% boost states
  expect(speakerIcon(true, 130, true)).toEqual({ name: "volume-mute", tone: "destructive" });
  expect(speakerIcon(false, 0, true)).toEqual({ name: "volume-mute", tone: "muted" });
  expect(speakerIcon(false, 0, false)).toEqual({ name: "volume-mute", tone: "muted" });
  expect(speakerIcon(false, 85, true)).toEqual({ name: "volume", tone: "secondary" });
  expect(speakerIcon(false, 100, true)).toEqual({ name: "volume", tone: "secondary" });
  expect(speakerIcon(false, 130, true)).toEqual({ name: "volume-boost", tone: "primary" });
  expect(speakerIcon(false, 130, false)).toEqual({ name: "volume", tone: "secondary" });

  // 2. Reset restores 100%, Bluetooth dims 200% scale & disables app sliders, and Audio Privacy button works
  let mode: "wired" | "bluetooth" | "empty-privacy" = "wired";
  let spotifyVol = 140;
  let spotifyTapped = true;
  const providers: string[] = [];

  const makeSnap = () => {
    if (mode === "empty-privacy") {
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
    const bt = mode === "bluetooth";
    return {
      outputs: [
        { id: 1, name: "MacBook Pro Speakers", bluetooth: false },
        { id: 3, name: "AirPods Pro", bluetooth: true },
      ],
      selected: bt ? 3 : 1,
      volume: 65,
      can_set_volume: true,
      muted: false,
      can_mute: true,
      warning: null,
      apps: [
        {
          id: "spotify",
          name: "Spotify",
          bundle: "com.spotify.client",
          playing: true,
          volume: bt ? 100 : spotifyVol,
          muted: false,
          tapped: bt ? false : spotifyTapped,
          can_mix: !bt,
          excluded: false,
          optInAvailable: false,
          warning: bt ? "Bluetooth mixing awaits the latency trial" : null,
        },
      ],
    };
  };

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    colorScheme: "dark",
    width: 748,
    height: 476,
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Bip.audio": (action: string, id: string) => {
          if (action === "reset" && id === "spotify") {
            spotifyVol = 100;
            spotifyTapped = false;
          } else if (action === "output" && id === "3") {
            mode = "bluetooth";
          }
          return makeSnap();
        },
        "Bip.provider": (name: string) => {
          providers.push(name);
        },
      },
    },
  });

  await app.press("id:tab-mixer");
  await app.waitFor("id:mixer-reset-spotify");
  expect(app.texts()).toContain("140%");

  // Reset restores 100% and removes the reset icon button
  await app.press("id:mixer-reset-spotify");
  await app.waitUntil(() => !app.shows("id:mixer-reset-spotify"));
  expect(app.texts()).toContain("100%");

  // Switching to Bluetooth disables per-app slider/mute and dims 200% scale out of amber
  await app.press("id:mixer-output");
  await app.waitFor("AirPods Pro · Bluetooth");
  await app.press("AirPods Pro · Bluetooth");
  await app.waitFor("text:Bluetooth mixing awaits the latency trial");
  expect(app.spanStyle("id:mixer-scale-200 >> text:200%").color).not.toBe("#f59e0bff");

  // Empty output list + System Audio Recording warning shows No outputs, Volume unavailable, and Audio Privacy… button
  mode = "empty-privacy";
  await app.press("id:tab-clipboard");
  await app.press("id:tab-mixer");
  await app.waitFor("id:mixer-privacy");
  expect(app.texts()).toContain("No outputs");
  expect(app.texts()).toContain("Volume unavailable");
  await app.press("id:mixer-privacy");
  await app.waitUntil(() => providers.includes("audio"));
});

test("Cleaning Mode (C7): pure-black minimal overlay with keyboard icon, 5 progress dots, Esc × 5, Unlock, and compact corner mode", async () => {
  let progress = 2;
  let stopped = false;

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 476,
    clock: {},
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Bip.cleaning": (action: string) => {
          if (action === "stop") {
            stopped = true;
            return { active: false, progress: 0, warning: null };
          }
          return { active: !stopped, progress, warning: null };
        },
      },
    },
  });

  await app.press("id:tab-cleaning");
  await app.clock!.runFor(150);

  const cleaningWinId = app.windowIds().find(id => id.startsWith("cleaning-"));
  expect(cleaningWinId).toBeDefined();
  const displayId = cleaningWinId!.slice("cleaning-".length);

  // Minimal full-screen blackout overlay contents
  await app.waitFor(`id:cleaning-overlay-${displayId}`);
  expect(app.shows(`id:cleaning-icon-${displayId}`)).toBe(true);
  expect(app.texts()).toContain("Keyboard Locked");
  expect(app.texts()).toContain("Esc × 5");
  expect(app.texts()).toContain("Unlock");
  expect(app.texts().some(t => t.includes("Press Escape five times"))).toBe(false);

  // 5 functional Escape progress dots reflecting count = 2
  for (let i = 0; i < 5; i++) {
    expect(app.shows(`id:cleaning-dot-${displayId}-${i}`)).toBe(true);
  }
  await app.waitUntil(() => app.accessibility(`id:cleaning-progress-${displayId}`)?.label === "2 of 5 Escape presses");

  // Switch to minimal corner-card compact mode ("Keep screen visible")
  await app.press(`id:cleaning-visibility-${displayId}`);
  await app.waitFor(`id:cleaning-compact-${displayId}`);
  expect(app.texts()).toContain("Keep screen visible");
  expect(app.shows(`id:cleaning-icon-${displayId}`)).toBe(true);
  expect(app.shows(`id:cleaning-unlock-${displayId}`)).toBe(true);

  // Unlock stops the lock and closes the overlay
  await app.press(`id:cleaning-unlock-${displayId}`);
  await app.waitFor("text:cleaning:closed");
  expect(stopped).toBe(true);
});

test("Cleaning Mode (C7): fails open cleanly on Secure Input rejection, mid-session tap disable, stop retry, and unmount", async () => {
  let scenario: "secure-input" | "tap-disabled" | "stop-retry" | "unmount" = "secure-input";
  let stopCalls = 0;
  let stopShouldFailOnce = false;
  let statusPolls = 0;

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 476,
    clock: {},
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Bip.cleaning": (action: string) => {
          if (action === "stop") {
            stopCalls++;
            if (stopShouldFailOnce) {
              stopShouldFailOnce = false;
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
          if (scenario === "tap-disabled" && statusPolls >= 1) {
            return { active: false, progress: 0, warning: "macOS disabled the cleaning input guard" };
          }
          return { active: true, progress: Math.min(4, statusPolls), warning: null };
        },
      },
    },
  });

  // 1. Secure Input rejection fails open immediately with clean error (no "Error: " prefix)
  await app.press("id:tab-cleaning");
  await app.clock!.runFor(150);
  await app.waitFor("text:cleaning:closed:Cleaning mode is unavailable while Secure Input is on");
  expect(stopCalls).toBeGreaterThanOrEqual(1);

  // 2. Mid-session tap disable closes automatically with kernel warning
  scenario = "tap-disabled";
  await app.press("id:tab-cleaning");
  await app.clock!.runFor(350);
  await app.waitFor("text:cleaning:closed:macOS disabled the cleaning input guard");

  // 3. Failed stop keeps overlay open, shows problem, and lets Unlock retry succeed
  scenario = "stop-retry";
  stopShouldFailOnce = true;
  await app.press("id:tab-cleaning");
  await app.clock!.runFor(150);
  const winId = app.windowIds().find(id => id.startsWith("cleaning-"))!;
  const displayId = winId.slice("cleaning-".length);
  await app.waitFor(`id:cleaning-unlock-${displayId}`);
  await app.press(`id:cleaning-unlock-${displayId}`);
  await app.waitFor("text:The keyboard is still locked");
  // Toggle compact mode and back while locked
  await app.press(`id:cleaning-visibility-${displayId}`);
  await app.waitFor(`id:cleaning-compact-${displayId}`);
  await app.press(`id:cleaning-visibility-${displayId}`);
  await app.waitFor(`id:cleaning-overlay-${displayId}`);
  // Second Unlock succeeds
  await app.press(`id:cleaning-unlock-${displayId}`);
  await app.waitFor("text:cleaning:closed");

  // 4. Unmounting Cleaning while active fails open by calling Bip.cleaning("stop")
  scenario = "unmount";
  const stopsBeforeUnmount = stopCalls;
  await app.press("id:tab-cleaning");
  await app.clock!.runFor(150);
  await app.waitFor(`id:cleaning-overlay-${displayId}`);
  await app.press("id:tab-clipboard");
  await app.waitUntil(() => stopCalls > stopsBeforeUnmount);
});

test("Manage Extensions: V5 cards, Toggle enable/disable, [access] capability chips, Approve / Revoke / Reload, and error badges", async () => {
  const events: string[] = [];
  let extList = [
    {
      name: "ai-usage",
      title: "AI Usage",
      enabled: true,
      approved: true,
      commands: [{ id: "ext:ai-usage/show", title: "Show Usage", action: false }],
      search: false,
      background: [180],
      launcher: ["limits"],
      island: ["limits"],
      permissions: ["exec: agy, codex", "net: api.example.com"],
      error: null,
    },
    {
      name: "clip-sync",
      title: "Clip Sync",
      enabled: false,
      approved: false,
      commands: [{ id: "ext:clip-sync/run", title: "Sync Now", action: true }],
      search: false,
      background: [],
      launcher: [],
      island: [],
      permissions: ["clipboard", "secrets", "inherit_permissions"],
      error: null,
    },
    {
      name: "broken-ext",
      title: "Broken Ext",
      enabled: false,
      approved: true,
      commands: [],
      search: false,
      background: [],
      launcher: [],
      island: [],
      permissions: [],
      error: "Invalid manifest: missing entry",
    },
  ];

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 476,
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Extensions.list": () => extList.map(e => ({ ...e })),
        "Extensions.setEnabled": (name: string, enabled: boolean) => {
          events.push(`setEnabled:${name}:${enabled}`);
          extList = extList.map(e => (e.name === name ? { ...e, enabled } : e));
        },
        "Extensions.approve": (name: string) => {
          events.push(`approve:${name}`);
          extList = extList.map(e => (e.name === name ? { ...e, approved: true, enabled: true } : e));
        },
        "Extensions.revoke": (name: string) => {
          events.push(`revoke:${name}`);
          extList = extList.map(e => (e.name === name ? { ...e, approved: false, enabled: false } : e));
        },
        "Extensions.reload": (name: string) => {
          events.push(`reload:${name}`);
        },
      },
    },
  });

  await app.press("id:tab-extensions");
  await app.waitFor("id:extension-card-ai-usage");

  // Cards, capability chips, status badges, error badge, NO footer bar, NO decorative dots
  expect(app.shows("id:extension-card-clip-sync")).toBe(true);
  expect(app.shows("id:extension-card-broken-ext")).toBe(true);
  expect(app.shows("id:cap-ai-usage-0")).toBe(true);
  expect(app.shows("id:cap-ai-usage-1")).toBe(true);
  expect(app.shows("id:cap-clip-sync-0")).toBe(true);
  expect(app.shows("id:cap-clip-sync-1")).toBe(true);
  expect(app.shows("id:cap-clip-sync-2")).toBe(true);
  expect(app.shows("id:error-broken-ext")).toBe(true);
  expect(app.texts()).toContain("Needs Approval");
  expect(app.texts()).toContain("Enabled");
  expect(app.texts()).toContain("Unavailable");
  expect(app.texts()).toContain("clipboard");
  expect(app.texts()).toContain("secrets");
  expect(app.texts()).toContain("inherit_permissions");
  expect(app.texts().includes("•")).toBe(false);

  // Reload, Toggle disable, Approve, Revoke
  await app.press("id:reload-ai-usage");
  expect(events).toContain("reload:ai-usage");

  await app.press("id:toggle-ai-usage");
  await app.waitUntil(() => events.includes("setEnabled:ai-usage:false"));

  await app.press("id:approve-clip-sync");
  await app.waitUntil(() => events.includes("approve:clip-sync"));
  await app.waitFor("id:revoke-clip-sync");

  await app.press("id:revoke-clip-sync");
  await app.waitUntil(() => events.includes("revoke:clip-sync"));
});
