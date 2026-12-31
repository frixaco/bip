import { describe, expect, test } from "nsh/test";
import { find, findGone, openHarness } from "./harness/app";
import { AI_USAGE_EXT_FIXTURE } from "./harness/fixtures";

describe("Manage Extensions component", () => {
  test("live engine status, call count, 256 MB limit, expandable logs drawer, and confirmed Remove", async () => {
    const removed: string[] = [];
    let rows = [
      {
        ...AI_USAGE_EXT_FIXTURE,
        activeViews: 2,
        calls: 42,
        logs: ["Permissions approved", "toast: Refreshed quotas"],
      },
      {
        name: "scratch-pad",
        title: "Scratch Pad",
        version: "0.2.0",
        bundled: false,
        installed: true,
        source: "local",
        canUpdate: false,
        enabled: true,
        approved: true,
        commands: [],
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
    ];

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 540,
      storage: { "harness.tab": "extensions" },
      bipNative: {
        "Extensions.list": () => rows,
        "Extensions.remove": (name: string) => {
          removed.push(name);
          rows = rows.filter(r => r.name !== name);
          return null;
        },
      },
    });

    await find(app, "role:region[AI Usage extension]");
    expect(app.shows("label:Remove AI Usage")).toBe(false);
    expect(app.shows("label:Remove Scratch Pad")).toBe(true);

    expect(app.texts()).toContain("Running");
    expect(app.texts()).toContain("Idle");
    expect(app.texts()).toContain("42 calls · 256 MB limit · 2 views");
    expect(app.texts()).toContain("0 calls · 256 MB limit");

    // Logs drawer expands and collapses
    expect(app.texts()).toContain("Logs (2)");
    expect(app.texts()).not.toContain("Permissions approved");
    await app.press("label:Show logs for AI Usage");
    await find(app, "Permissions approved");
    expect(app.texts()).toContain("toast: Refreshed quotas");
    await app.press("label:Hide logs for AI Usage");
    await findGone(app, "Permissions approved");

    // Empty logs drawer
    await app.press("label:Show logs for Scratch Pad");
    await find(app, "No runtime logs yet");

    // Remove confirmation: Escape, Cancel, then Confirm
    await app.press("label:Remove Scratch Pad");
    await find(app, "Remove Scratch Pad?");
    await app.keyboard.press("escape");
    await findGone(app, "Remove Scratch Pad?");
    expect(removed).toEqual([]);
    expect(app.shows("role:region[Scratch Pad extension]")).toBe(true);

    await app.press("label:Remove Scratch Pad");
    await find(app, "Remove Scratch Pad?");
    await app.press("Cancel");
    await findGone(app, "Remove Scratch Pad?");
    expect(removed).toEqual([]);

    await app.press("label:Remove Scratch Pad");
    await find(app, "Remove Scratch Pad?");
    await app.press("role:alertdialog[Remove Scratch Pad?] >> Remove");
    await findGone(app, "role:region[Scratch Pad extension]");
    expect(removed).toEqual(["scratch-pad"]);
    expect(app.shows("role:region[AI Usage extension]")).toBe(true);
    expect(app.texts()).not.toContain("No runtime logs yet");
  });

  test("a broken local manifest is removable, never offered as a bundled install, and reports removal failures", async () => {
    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 540,
      storage: { "harness.tab": "extensions" },
      bipNative: {
        "Extensions.list": () => [
          {
            name: "locked-ext",
            title: "Locked Ext",
            bundled: false,
            installed: false, // A failed manifest scan leaves this at the host default.
            source: "user",
            enabled: false,
            approved: false,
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
            logs: [],
          },
        ],
        "Extensions.remove": () => {
          throw new Error("Permission denied");
        },
      },
    });

    await find(app, "extension.toml: missing entry");
    expect(app.shows("label:Install Locked Ext")).toBe(false);
    await app.press("Install…");
    expect(app.shows("label:Install Locked Ext")).toBe(false);
    await find(app, "1 call · 256 MB limit");
    await app.press("label:Remove Locked Ext");
    await find(app, "Remove Locked Ext?");
    await app.press("role:alertdialog[Remove Locked Ext?] >> Remove");
    await find(app, "Couldn’t remove extension: Permission denied");
  });

  test("inline settings let you clear text but never prefill or overwrite secrets with empty values", async () => {
    const settingsSaved: Array<[string, string, unknown]> = [];
    const secretsSaved: Array<[string, string, string | null]> = [];
    let hasSecret = true;
    let choiceValue = "20";
    let sounds = true;

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 680,
      storage: { "harness.tab": "extensions" },
      bipNative: {
        "Extensions.list": () => [
          {
            ...AI_USAGE_EXT_FIXTURE,
            settings: [
              { key: "claude_api_key", title: "Claude API Key", kind: "secret", hasSecret, value: null, placeholder: "sk-ant-…" },
              { key: "limit_warning", title: "Low Quota Warning", kind: "choice", options: ["10", "20", "30"], value: choiceValue },
            ],
          },
          {
            name: "amp",
            title: "Amp",
            bundled: true,
            installed: true,
            source: "bundled",
            enabled: true,
            approved: true,
            commands: [],
            search: false,
            background: [],
            launcher: [],
            island: [],
            permissions: [],
            settings: [
              { key: "sounds", title: "Play sounds", kind: "bool", value: sounds },
              { key: "terminal_bundle_id", title: "Host App Bundle ID", kind: "string", value: "com.apple.Terminal" },
            ],
            error: null,
            running: true,
            activeViews: 0,
            calls: 0,
            heapLimitMb: 256,
            logs: [],
          },
        ],
        "Extensions.setSetting": (name: string, key: string, value: unknown) => {
          settingsSaved.push([name, key, value]);
          if (name === "ai-usage" && key === "limit_warning") choiceValue = String(value);
          if (name === "amp" && key === "sounds") sounds = Boolean(value);
        },
        "Extensions.setSecret": (name: string, key: string, value: string | null) => {
          secretsSaved.push([name, key, value]);
          hasSecret = value !== null;
        },
      },
    });

    await find(app, "role:region[AI Usage extension]");
    await app.press("label:Show settings for AI Usage");
    await find(app, "role:region[AI Usage settings]");
    expect(app.texts()).toContain("Saved in Keychain");
    expect(app.value("label:Claude API Key")).toBe("");
    expect(app.enabled("label:Save Claude API Key")).toBe(false);

    await app.press("role:region[AI Usage settings] >> 30");
    expect(settingsSaved).toContainEqual(["ai-usage", "limit_warning", "30"]);

    await app.press("role:region[AI Usage settings] >> Remove");
    expect(secretsSaved).toContainEqual(["ai-usage", "claude_api_key", null]);
    expect(app.shows("role:region[AI Usage settings] >> Remove")).toBe(false);

    await app.type("label:Claude API Key", "sk-ant-test-123");
    await app.press("role:region[AI Usage settings] >> Save");
    expect(secretsSaved).toContainEqual(["ai-usage", "claude_api_key", "sk-ant-test-123"]);
    expect(app.shows("role:region[AI Usage settings] >> Remove")).toBe(true);
    expect(app.value("label:Claude API Key")).toBe("");

    await app.press("label:Show settings for Amp");
    await find(app, "role:region[Amp settings]");
    await app.press("label:Play sounds");
    expect(settingsSaved).toContainEqual(["amp", "sounds", false]);
    await app.clear("label:Host App Bundle ID");
    await app.press("label:Save Host App Bundle ID");
    expect(settingsSaved).toContainEqual(["amp", "terminal_bundle_id", ""]);
  });

  test("install panel, available bundled install, verify banner, and git update", async () => {
    const installed: string[] = [];
    const verified: string[] = [];
    const updated: string[] = [];
    let ampInstalled = false;

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 680,
      storage: { "harness.tab": "extensions" },
      bipNative: {
        "Extensions.list": () => [
          AI_USAGE_EXT_FIXTURE,
          {
            name: "amp",
            title: "Amp",
            bundled: true,
            installed: ampInstalled,
            source: "bundled",
            enabled: ampInstalled,
            approved: ampInstalled,
            commands: [],
            search: false,
            background: [],
            launcher: [],
            island: [],
            permissions: [],
            error: null,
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
            commands: [],
            search: false,
            background: [],
            launcher: [],
            island: [],
            permissions: [],
            error: null,
          },
        ],
        "Extensions.install": (source: string) => {
          installed.push(source);
          if (source === "bundled:amp") ampInstalled = true;
        },
        "Extensions.verify": (target: string) => {
          verified.push(target);
          return target === "ai-usage"
            ? { ok: true, name: "ai-usage", title: "AI Usage", permissions: ["exec:codex"], entries: 3, error: null }
            : { ok: true, name: "remote-ext", title: "Remote Ext", permissions: ["Network: api.example.com"], entries: 3, error: null };
        },
        "Extensions.update": (name: string) => {
          updated.push(name);
        },
      },
    });

    await find(app, "role:region[AI Usage extension]");
    expect(app.shows("label:Remove AI Usage")).toBe(false);
    expect(app.shows("role:region[My Git Ext extension] >> Update")).toBe(true);
    expect(app.shows("label:Remove My Git Ext")).toBe(true);

    // Available bundled install
    expect(app.shows("role:region[Amp extension] >> label:Install Amp")).toBe(true);
    expect(app.shows("label:Verify Amp")).toBe(false);
    await app.press("label:Install Amp");
    expect(installed).toContain("bundled:amp");
    await findGone(app, "label:Install Amp");
    await find(app, "label:Verify Amp");

    // Verify installed extension
    await app.press("role:region[AI Usage extension] >> Verify");
    await find(app, "Verified · 3 entries · 1 permission");
    expect(verified).toContain("ai-usage");

    // Git update
    await app.press("role:region[My Git Ext extension] >> Update");
    expect(updated).toEqual(["my-git-ext"]);

    // Install panel external source verify + install
    await app.press("Install…");
    await find(app, "label:Extension source path or git URL");
    const url = "https://github.com/example/remote-ext.git";
    await app.type("label:Extension source path or git URL", url);
    await app.press("label:Verify extension source");
    await find(app, "Network: api.example.com");
    expect(app.texts().some(t => t.includes("Remote Ext · 3 entries"))).toBe(true);

    await app.press("label:Install extension");
    expect(installed).toContain(url);
    await findGone(app, "label:Extension source path or git URL");
  });

  test("cards show access requests, enable/disable, Approve/Revoke/Reload, and manifest errors", async () => {
    const calls: string[] = [];
    let clipApproved = false;
    let aiEnabled = true;

    const app = await openHarness("./harness/feature-views.tsx", {
      width: 748,
      height: 540,
      storage: { "harness.tab": "extensions" },
      bipNative: {
        "Extensions.list": () => [
          {
            name: "ai-usage",
            title: "AI Usage",
            enabled: aiEnabled,
            approved: true,
            commands: [{ id: "ext:ai-usage/show", title: "AI Usage", action: false }],
            search: false,
            background: [180],
            launcher: ["ai-usage/limits"],
            island: ["ai-usage/limits"],
            permissions: ["exec:codex", "net:api.anthropic.com"],
            error: null,
          },
          {
            name: "clip-sync",
            title: "Clip Sync",
            enabled: false,
            approved: clipApproved,
            commands: [{ id: "ext:clip-sync/show", title: "Clip Sync", action: false }],
            search: false,
            background: [60],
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
        ],
        "Extensions.reload": (name: string) => { calls.push(`reload:${name}`); },
        "Extensions.setEnabled": (name: string, val: boolean) => {
          calls.push(`enabled:${name}:${val}`);
          if (name === "ai-usage") aiEnabled = val;
        },
        "Extensions.approve": (name: string) => {
          calls.push(`approve:${name}`);
          if (name === "clip-sync") clipApproved = true;
        },
        "Extensions.revoke": (name: string) => {
          calls.push(`revoke:${name}`);
          if (name === "clip-sync") clipApproved = false;
        },
      },
    });

    await find(app, "role:region[AI Usage extension]");
    expect(app.shows("role:region[Clip Sync extension]")).toBe(true);
    expect(app.shows("role:region[Broken Ext extension]")).toBe(true);

    for (const label of ["Needs Approval", "Unavailable", "clipboard · secrets · inherit_permissions", "Invalid manifest: missing entry"]) {
      expect(app.texts()).toContain(label);
    }
    expect(app.texts()).not.toContain("•");

    expect(app.shows("label:Open: AI Usage (ai-usage)")).toBe(true);
    await app.press("role:region[AI Usage extension] >> Reload");
    await app.press("label:Disable AI Usage");
    await find(app, "label:Enable AI Usage");
    expect(app.shows("label:Open: AI Usage (ai-usage)")).toBe(false);
    await app.press("label:Approve Clip Sync");
    await find(app, "role:region[Clip Sync extension] >> Revoke");
    await app.press("role:region[Clip Sync extension] >> Revoke");

    expect(calls).toEqual([
      "reload:ai-usage",
      "enabled:ai-usage:false",
      "approve:clip-sync",
      "revoke:clip-sync",
    ]);
  });
});
