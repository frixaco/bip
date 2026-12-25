import { expect, open, test } from "nsh/test";

test("Manage Extensions (M3-24b): live engine status, call count, 256 MB limit, expandable logs drawer, and confirmed Remove", async () => {
  const removed: string[] = [];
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
      enabled: true,
      approved: true,
      commands: [],
      search: true,
      background: [],
      launcher: [],
      island: [],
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
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Extensions.list": () => extList.map(e => ({ ...e, logs: [...e.logs] })),
        "Extensions.remove": (name: string) => {
          removed.push(name);
          extList = extList.filter(e => e.name !== name);
        },
      },
    },
  });

  await app.press("id:tab-extensions");
  await app.waitFor("id:extension-card-ai-usage");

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
  expect(app.shows("id:remove-scratch-pad")).toBe(true);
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

test("Manage Extensions (M3-24b): surfaces host error when Extensions.remove fails", async () => {
  const extList = [
    {
      name: "locked-ext",
      title: "Locked Ext",
      enabled: false,
      approved: true,
      commands: [],
      search: false,
      background: [],
      launcher: [],
      island: [],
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
    modules: {
      "bip-native": {
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
            : [],
        "Extensions.list": () => extList.map(e => ({ ...e, logs: [...e.logs] })),
        "Extensions.remove": () => {
          throw new Error("Permission denied");
        },
      },
    },
  });

  await app.press("id:tab-extensions");
  await app.waitFor("id:extension-card-locked-ext");

  // Even broken/unavailable extensions expose the Remove button and singular call count
  expect(app.texts()).toContain("1 call · 256 MB limit");
  await app.press("id:remove-locked-ext");
  await app.waitFor("id:remove-extension-dialog");
  await app.press("id:remove-extension-confirm");
  await app.waitFor("text:Couldn’t remove extension: Permission denied");
});
