import { expect, open, test } from "nsh/test";

test("Manage Extensions: live engine status, call count, 256 MB limit, expandable logs drawer, and confirmed Remove", async () => {
  const removed: string[] = [];
  let extList = [
    {
      name: "ai-usage",
      title: "AI Usage",
      bundled: true,
      installed: true,
      source: "bundled",
      canUpdate: false,
      enabled: true,
      approved: true,
      commands: [{ id: "ext:ai-usage/show", title: "Show Usage", action: false }],
      search: false,
      background: [180],
      launcher: ["ai-usage/limits"],
      island: ["ai-usage/limits"],
      widgets: [
        { id: "ai-usage/limits", title: "AI Limits", surfaces: ["launcher", "island"], launcherSpan: 8, islandSize: "half" },
      ],
      settings: [],
      permissions: ["Run programs: agy, codex"],
      error: null,
      running: true,
      activeViews: 2,
      lastUsedMs: Date.now() - 5000,
      calls: 42,
      heapLimitMb: 256,
      logs: ["Permissions approved", "toast: Refreshed quotas"],
    },
    {
      name: "scratch-pad",
      title: "Scratch Pad",
      bundled: false,
      installed: true,
      source: "local",
      canUpdate: false,
      enabled: true,
      approved: true,
      commands: [],
      search: true,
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
  ];

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 540,
    storage: { "harness.tab": "extensions" },
    modules: {
      "bip-native": {
        "Extensions.list": () => extList.map(e => ({ ...e, logs: [...e.logs] })),
        "Extensions.remove": (name: string) => {
          removed.push(name);
          extList = extList.filter(e => e.name !== name);
        },
      },
    },
  });

  await app.waitFor("id:extension-card-ai-usage");

  // Pure bundled extension hides Remove button; user/local extension exposes it
  expect(app.shows("id:remove-ai-usage")).toBe(false);
  expect(app.shows("id:remove-scratch-pad")).toBe(true);

  // Live engine status (Running vs Idle), call counts, active views, and 256 MB heap limit
  expect(app.shows("id:runtime-ai-usage")).toBe(true);
  expect(app.shows("id:runtime-scratch-pad")).toBe(true);
  expect(app.texts()).toContain("Running");
  expect(app.texts()).toContain("Idle");
  expect(app.texts()).toContain("42 calls · 256 MB limit · 2 views");
  expect(app.texts()).toContain("0 calls · 256 MB limit");

  // Logs drawer starts collapsed; opening displays recent logs, second press collapses it
  expect(app.shows("id:logs-drawer-ai-usage")).toBe(false);
  expect(app.texts()).toContain("Logs (2)");
  await app.press("id:logs-toggle-ai-usage");
  await app.waitFor("id:logs-drawer-ai-usage");
  expect(app.texts()).toContain("Permissions approved");
  expect(app.texts()).toContain("toast: Refreshed quotas");
  await app.press("id:logs-toggle-ai-usage");
  await app.waitUntil(() => !app.shows("id:logs-drawer-ai-usage"));

  // Empty logs drawer shows calm empty message
  await app.press("id:logs-toggle-scratch-pad");
  await app.waitFor("id:logs-drawer-scratch-pad");
  expect(app.texts()).toContain("No runtime logs yet");

  // Destructive Remove opens confirmation DialogBox; Escape cancels without removing
  await app.press("id:remove-scratch-pad");
  await app.waitFor("id:remove-extension-dialog");
  expect(app.texts()).toContain("Remove Scratch Pad?");
  await app.keyboard.press("Escape");
  await app.waitUntil(() => !app.shows("id:remove-extension-dialog"));
  expect(removed).toEqual([]);
  expect(app.shows("id:extension-card-scratch-pad")).toBe(true);

  // Cancel button also keeps the extension
  await app.press("id:remove-scratch-pad");
  await app.waitFor("id:remove-extension-dialog");
  await app.press("id:remove-extension-cancel");
  await app.waitUntil(() => !app.shows("id:remove-extension-dialog"));
  expect(removed).toEqual([]);
  expect(app.shows("id:extension-card-scratch-pad")).toBe(true);

  // Confirming Remove invokes Extensions.remove, updates the list, and clears stale state
  await app.press("id:remove-scratch-pad");
  await app.waitFor("id:remove-extension-dialog");
  await app.press("id:remove-extension-confirm");
  await app.waitUntil(() => !app.shows("id:extension-card-scratch-pad"));
  expect(removed).toEqual(["scratch-pad"]);
  expect(app.shows("id:extension-card-ai-usage")).toBe(true);
  expect(app.shows("id:logs-drawer-scratch-pad")).toBe(false);
});

test("Manage Extensions: surfaces host error when Extensions.remove fails", async () => {
  const extList = [
    {
      name: "locked-ext",
      title: "Locked Ext",
      bundled: false,
      installed: true,
      source: "user",
      canUpdate: false,
      enabled: false,
      approved: true,
      commands: [],
      search: false,
      background: [],
      launcher: [],
      island: [],
      widgets: [],
      settings: [],
      permissions: [],
      error: "extension.toml: missing entry",
      running: false,
      activeViews: 0,
      lastUsedMs: null,
      calls: 1,
      heapLimitMb: 256,
      logs: ["Compile error: syntax"],
    },
  ];

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 540,
    storage: { "harness.tab": "extensions" },
    modules: {
      "bip-native": {
        "Extensions.list": () => extList.map(e => ({ ...e, logs: [...e.logs] })),
        "Extensions.remove": () => {
          throw new Error("Permission denied");
        },
      },
    },
  });

  await app.waitFor("id:extension-card-locked-ext");

  // Even broken/unavailable extensions expose the Remove button and singular call count
  expect(app.texts()).toContain("1 call · 256 MB limit");
  await app.press("id:remove-locked-ext");
  await app.waitFor("id:remove-extension-dialog");
  await app.press("id:remove-extension-confirm");
  await app.waitFor("text:Couldn’t remove extension: Permission denied");
});

test("Manage Extensions: inline settings drawer persists choice, secret (never prefilled), and bool toggles", async () => {
  const settingCalls: Array<{ name: string; key: string; value: unknown }> = [];
  const secretCalls: Array<{ name: string; key: string; value: string | null }> = [];
  let limitWarning = "20";
  let hasClaudeSecret = true;
  let ampSounds = true;

  const list = () => [
    {
      name: "ai-usage",
      title: "AI Usage",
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
        { id: "ai-usage/limits", title: "AI Limits", surfaces: ["launcher", "island"], launcherSpan: 8, islandSize: "half" },
      ],
      settings: [
        {
          key: "claude_api_key",
          title: "Claude API Key",
          kind: "secret",
          description: "Stored in Keychain",
          options: [],
          placeholder: "sk-ant-…",
          defaultValue: null,
          value: null,
          hasSecret: hasClaudeSecret,
        },
        {
          key: "limit_warning",
          title: "Low quota threshold (%)",
          kind: "choice",
          description: "Highlight rings at or below this percentage.",
          options: ["10", "20", "30"],
          placeholder: null,
          defaultValue: "20",
          value: limitWarning,
          hasSecret: false,
        },
      ],
      permissions: ["Run programs: codex, agy", "Secrets"],
      error: null,
      running: true,
      activeViews: 1,
      lastUsedMs: null,
      calls: 5,
      heapLimitMb: 256,
      logs: [],
    },
    {
      name: "amp",
      title: "Amp",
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
        { id: "amp/threads", title: "Amp Threads", surfaces: ["launcher", "island"], launcherSpan: 6, islandSize: "half" },
      ],
      settings: [
        {
          key: "sounds",
          title: "Agent Sounds",
          kind: "bool",
          description: "Play a subtle sound when a thread finishes.",
          options: [],
          placeholder: null,
          defaultValue: true,
          value: ampSounds,
          hasSecret: false,
        },
      ],
      permissions: ["Run programs: amp"],
      error: null,
      running: true,
      activeViews: 0,
      lastUsedMs: null,
      calls: 3,
      heapLimitMb: 256,
      logs: [],
    },
  ];

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 640,
    storage: { "harness.tab": "extensions" },
    modules: {
      "bip-native": {
        "Extensions.list": () => list(),
        "Extensions.setSetting": (name: string, key: string, value: unknown) => {
          settingCalls.push({ name, key, value });
          if (name === "ai-usage" && key === "limit_warning" && typeof value === "string") {
            limitWarning = value;
          }
          if (name === "amp" && key === "sounds" && typeof value === "boolean") {
            ampSounds = value;
          }
        },
        "Extensions.setSecret": (name: string, key: string, value: string | null) => {
          secretCalls.push({ name, key, value });
          if (name === "ai-usage" && key === "claude_api_key") {
            hasClaudeSecret = value !== null && value.length > 0;
          }
        },
      },
    },
  });

  await app.waitFor("id:settings-toggle-ai-usage");

  // Open ai-usage inline settings drawer
  await app.press("id:settings-toggle-ai-usage");
  await app.waitFor("id:settings-drawer-ai-usage");
  expect(app.texts()).toContain("Saved in Keychain");
  // Secret input must never be prefilled
  expect(app.value("id:ext-setting-ai-usage-claude_api_key")).toBe("");

  // Changing choice setting calls Extensions.setSetting
  await app.press("id:ext-setting-ai-usage-limit_warning-30");
  await app.waitUntil(() => settingCalls.length === 1);
  expect(settingCalls[0]).toEqual({ name: "ai-usage", key: "limit_warning", value: "30" });

  // Removing existing secret calls Extensions.setSecret(..., null)
  await app.press("id:ext-setting-remove-ai-usage-claude_api_key");
  await app.waitUntil(() => secretCalls.length === 1);
  expect(secretCalls[0]).toEqual({ name: "ai-usage", key: "claude_api_key", value: null });
  await app.waitUntil(() => !app.shows("id:ext-setting-remove-ai-usage-claude_api_key"));

  // Saving a new secret calls Extensions.setSecret with the entered key
  await app.type("id:ext-setting-ai-usage-claude_api_key", "sk-ant-test-123");
  await app.press("id:ext-setting-save-ai-usage-claude_api_key");
  await app.waitUntil(() => secretCalls.length === 2);
  expect(secretCalls[1]).toEqual({ name: "ai-usage", key: "claude_api_key", value: "sk-ant-test-123" });
  await app.waitFor("id:ext-setting-remove-ai-usage-claude_api_key");
  expect(app.value("id:ext-setting-ai-usage-claude_api_key")).toBe("");

  // Bool toggle on amp calls Extensions.setSetting
  await app.press("id:settings-toggle-amp");
  await app.waitFor("id:ext-setting-amp-sounds");
  await app.press("id:ext-setting-amp-sounds");
  await app.waitUntil(() => settingCalls.length === 2);
  expect(settingCalls[1]).toEqual({ name: "amp", key: "sounds", value: false });
});

test("Manage Extensions: install panel, available bundled install, verify banner, and git update", async () => {
  const verified: string[] = [];
  const installed: string[] = [];
  const updated: string[] = [];

  let ampInstalled = false;
  const list = () => [
    {
      name: "ai-usage",
      title: "AI Usage",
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
      widgets: [],
      settings: [],
      permissions: ["Run programs: codex, agy"],
      error: null,
      running: true,
      activeViews: 1,
      lastUsedMs: null,
      calls: 4,
      heapLimitMb: 256,
      logs: [],
    },
    {
      name: "amp",
      title: "Amp",
      bundled: true,
      installed: ampInstalled,
      source: "bundled",
      canUpdate: false,
      enabled: ampInstalled,
      approved: true,
      commands: [{ id: "ext:amp/show", title: "Amp Threads", action: false }],
      search: false,
      background: [15],
      launcher: ["amp/threads"],
      island: ["amp/threads"],
      widgets: [],
      settings: [],
      permissions: ["Run programs: amp"],
      error: null,
      running: false,
      activeViews: 0,
      lastUsedMs: null,
      calls: 0,
      heapLimitMb: 256,
      logs: [],
    },
    {
      name: "my-git-ext",
      title: "My Git Ext",
      bundled: false,
      installed: true,
      source: "git",
      canUpdate: true,
      enabled: true,
      approved: true,
      commands: [{ id: "ext:my-git-ext/run", title: "Run Git Ext", action: true }],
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
      calls: 2,
      heapLimitMb: 256,
      logs: [],
    },
  ];

  const app = await open("./FeatureViewsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 680,
    storage: { "harness.tab": "extensions" },
    modules: {
      "bip-native": {
        "Extensions.list": () => list(),
        "Extensions.verify": (target: string) => {
          verified.push(target);
          return {
            ok: true,
            name: target === "ai-usage" ? "ai-usage" : "remote-ext",
            title: target === "ai-usage" ? "AI Usage" : "Remote Ext",
            permissions: target === "ai-usage" ? ["Run programs: codex, agy"] : ["Network: api.example.com"],
            entries: 3,
            error: null,
          };
        },
        "Extensions.install": (source: string) => {
          installed.push(source);
          if (source === "bundled:amp") ampInstalled = true;
          return list()[1];
        },
        "Extensions.update": (name: string) => {
          updated.push(name);
          return list()[2];
        },
      },
    },
  });

  await app.waitFor("id:extension-card-amp");

  // Pure bundled extension hides Remove; git extension shows Update and Remove
  expect(app.shows("id:remove-ai-usage")).toBe(false);
  expect(app.shows("id:update-my-git-ext")).toBe(true);
  expect(app.shows("id:remove-my-git-ext")).toBe(true);

  // Available bundled extension shows "Available" status and Install button calling bundled:amp
  expect(app.texts()).toContain("Available");
  await app.waitFor("id:install-amp");
  await app.press("id:install-amp");
  await app.waitUntil(() => installed.includes("bundled:amp"));
  await app.waitUntil(() => !app.shows("id:install-amp"));

  // Verify on installed extension calls Extensions.verify and renders inline banner
  await app.press("id:verify-ai-usage");
  await app.waitFor("id:verify-result-ai-usage");
  expect(verified).toContain("ai-usage");
  expect(app.texts()).toContain("Verified · 3 entries · 1 permission");

  // Update on canUpdate git extension calls Extensions.update
  await app.press("id:update-my-git-ext");
  await app.waitUntil(() => updated.includes("my-git-ext"));
  expect(updated).toEqual(["my-git-ext"]);

  // Install panel: verify external source, render verify result, and submit install
  await app.press("id:extensions-install-toggle");
  await app.waitFor("id:extensions-install-input");
  await app.type("id:extensions-install-input", "https://github.com/example/remote-ext.git");
  await app.press("id:extensions-verify-source");
  await app.waitFor("id:extensions-verify-result");
  expect(verified).toContain("https://github.com/example/remote-ext.git");
  expect(app.texts()).toContain("Remote Ext · 3 entries");
  expect(app.texts()).toContain("Network: api.example.com");

  await app.press("id:extensions-install-submit");
  await app.waitUntil(() => installed.includes("https://github.com/example/remote-ext.git"));
  await app.waitUntil(() => !app.shows("id:extensions-install-panel"));
});

test("Manage Extensions: cards, Toggle enable/disable, [access] capability chips, Approve / Revoke / Reload, and error badges", async () => {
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
    storage: { "harness.tab": "extensions" },
    modules: {
      "bip-native": {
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
