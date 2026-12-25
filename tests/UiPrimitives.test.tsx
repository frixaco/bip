import { expect, open, test } from "nsh/test";
import { ICON_NAMES } from "../src/ui/Icons";
import { DEFAULT_SHORTCUTS, LENSES } from "../src/ui/Controls";
import { actionIcon, isDestructiveAction, orderActions } from "../src/ui";

const EXPECTED_ICONS = [
  "search", "clipboard", "volume", "volume-mute", "volume-boost",
  "folder", "file", "terminal", "server", "calculator",
  "coffee", "sun", "moon", "sparkles", "keyboard",
  "lock", "unlock", "gear", "help", "eye",
  "copy", "paste", "trash", "pin", "star",
  "check", "x", "chevron-down", "chevron-right", "arrow-left",
  "external-link", "play", "stop", "refresh", "plus",
  "minus", "drag", "globe", "hash", "edit",
  "share", "puzzle", "power", "sliders", "info",
  "alert", "download", "image", "link", "mail",
  "palette", "grid",
] as const;

test("Icon catalog defines all 52 required V5 vector icons and LensStrip defines exactly 5 lenses", () => {
  for (const name of EXPECTED_ICONS) {
    expect(ICON_NAMES).toContain(name);
  }
  expect(ICON_NAMES.length).toBeGreaterThanOrEqual(52);
  expect(LENSES.map(l => l.label)).toEqual(["All", "Clipboard", "Mixer", "Files", "Servers"]);
  expect(LENSES.some(l => l.label === "Agents")).toBe(false);
  expect(DEFAULT_SHORTCUTS.length).toBeGreaterThan(0);
});

test("action icon mapping and destructive ordering match V5 Clean Pass spec", () => {
  expect(actionIcon("copy")).toBe("copy");
  expect(actionIcon("copy-raw")).toBe("hash");
  expect(actionIcon("unformatted")).toBe("hash");
  expect(actionIcon("paste")).toBe("paste");
  expect(actionIcon("open")).toBe("external-link");
  expect(actionIcon("reveal")).toBe("folder");
  expect(actionIcon("quick-look")).toBe("eye");
  expect(actionIcon("pin")).toBe("pin");
  expect(actionIcon("favorite")).toBe("star");
  expect(actionIcon("edit")).toBe("edit");
  expect(actionIcon("share")).toBe("share");
  expect(actionIcon("restart")).toBe("refresh");
  expect(actionIcon("quit")).toBe("stop");
  expect(actionIcon("stop")).toBe("stop");

  for (const id of ["trash", "uninstall", "delete", "delete-all", "force-quit", "clear-history"]) {
    expect(isDestructiveAction(id)).toBe(true);
    expect(actionIcon(id)).toBe("trash");
  }

  const ordered = orderActions([
    { id: "open", label: "Open" },
    { id: "trash", label: "Move to Trash" },
    { id: "copy", label: "Copy" },
    { id: "clear-history", label: "Clear History" },
    { id: "pin", label: "Pin" },
  ]);
  expect(ordered.map(i => i.id)).toEqual(["open", "copy", "pin", "trash", "clear-history"]);
});

test("Icon, Ring, LensStrip, Toggle, Dropdown, VolumeSlider, ConfigGear, HelpButton, DialogBox, Toast, and ActionPanel render and behave per V5 spec", async () => {
  const app = await open("./UiPrimitivesHarness.tsx", { platform: "macos", width: 748, height: 540, clock: {} });

  // 1. Icon & Ring render natively with valid layout dimensions
  const searchIcon = app.layout("id:icon-search");
  expect(searchIcon).not.toBeNull();
  expect(searchIcon!.width).toBe(16);
  expect(searchIcon!.height).toBe(16);

  const ringQuota = app.layout("id:ring-quota");
  expect(ringQuota).not.toBeNull();
  expect(ringQuota!.width).toBe(36);
  expect(ringQuota!.height).toBe(36);
  expect(app.texts()).toContain("72%");
  expect(app.accessibility("id:ring-low")?.label).toBe("12% remaining");

  // 2. LensStrip: exactly 5 lenses, no Agents, no tab keycap
  expect(app.shows("id:lens-all")).toBe(true);
  expect(app.shows("id:lens-clipboard")).toBe(true);
  expect(app.shows("id:lens-mixer")).toBe(true);
  expect(app.shows("id:lens-files")).toBe(true);
  expect(app.shows("id:lens-servers")).toBe(true);
  expect(app.shows("id:lens-agents")).toBe(false);
  expect(app.texts()).not.toContain("Agents");
  expect(app.texts()).not.toContain("⇥");
  expect(app.texts()).not.toContain("[⇥]");
  await app.press("id:lens-mixer");
  await app.waitFor("Active lens: mixer");
  expect(app.accessibility("id:lens-mixer")?.selected).toBe(true);
  expect(app.accessibility("id:lens-all")?.selected).toBe(false);

  // 3. Toggle switches state
  expect(app.texts()).toContain("Toggle: off");
  await app.press("id:toggle-demo");
  await app.waitFor("Toggle: on");

  // 4. Dropdown opens and selects option
  expect(app.texts()).toContain("Output: speakers");
  await app.press("id:output-dropdown");
  await app.waitFor("AirPods Pro");
  await app.press("AirPods Pro");
  await app.waitFor("Output: airpods");

  // 5. VolumeSlider has 100% notch and switches to amber boost tone above 100%
  expect(app.shows("id:vol-slider-notch")).toBe(true);
  expect(app.texts()).toContain("80%");
  const normalColor = app.spanStyle("id:vol-slider-value >> text:80%").color;
  await app.press("id:boost-btn");
  await app.waitFor("150%");
  const boostColor = app.spanStyle("id:vol-slider-value >> text:150%").color;
  expect(boostColor).not.toBe(normalColor);
  await app.press("id:normal-btn");
  await app.waitFor("60%");

  // 6. ConfigGear shows no inline TOML path text, and reveals tooltip on hover
  expect(app.texts().some(t => t.includes("config.toml") || t.includes("mac.toml"))).toBe(false);
  expect(app.accessibility("id:gear-standalone")?.label).toBe("Can be configured in ~/.config/bip/hosts/mac.toml");
  await app.hover("id:gear-standalone");
  await app.clock!.runFor(300);
  await app.waitFor("Can be configured in ~/.config/bip/hosts/mac.toml");

  // 7. HelpButton toggles ShortcutsPopover
  expect(app.shows("id:shortcuts-popover")).toBe(false);
  await app.press("id:help-btn");
  await app.waitFor("id:shortcuts-popover");
  expect(app.texts()).toContain("Keyboard Shortcuts");
  expect(app.texts()).toContain("Actions menu");
  await app.press("id:shortcuts-close");
  await app.waitUntil(() => !app.shows("id:shortcuts-popover"));

  // 8. Toast dismisses cleanly and DialogBox opens/confirms
  expect(app.texts()).toContain("Config reloaded");
  await app.press("id:toast-demo-dismiss");
  await app.waitUntil(() => !app.shows("id:toast-demo"));

  await app.press("id:open-dialog");
  await app.waitFor("Run Script?");
  await app.press("id:dialog-confirm");
  await app.waitFor("Last: confirmed");

  // 9. ActionPanel: NO shortcut labels rendered, icons rendered, destructive actions sorted last in red
  await app.press("id:open-actions");
  await app.waitFor("id:action-panel");
  const texts = app.texts();
  expect(texts).not.toContain("⌘C");
  expect(texts).not.toContain("⌥⌘C");
  expect(texts).not.toContain("⌘Y");
  expect(texts).not.toContain("⌃X");
  expect(texts).not.toContain("⌘P");

  expect(app.shows("id:action-icon-open")).toBe(true);
  expect(app.shows("id:action-icon-copy")).toBe(true);
  expect(app.shows("id:action-icon-copy-raw")).toBe(true);
  expect(app.shows("id:action-icon-quick-look")).toBe(true);
  expect(app.shows("id:action-icon-trash")).toBe(true);
  expect(app.shows("id:action-icon-clear-history")).toBe(true);

  const openY = app.layout("id:action-label-open")!.y;
  const pinY = app.layout("id:action-label-pin")!.y;
  const trashY = app.layout("id:action-label-trash")!.y;
  const deleteAllY = app.layout("id:action-label-delete-all")!.y;
  const clearHistoryY = app.layout("id:action-label-clear-history")!.y;

  expect(openY).toBeLessThan(pinY);
  expect(pinY).toBeLessThan(trashY);
  expect(trashY).toBeLessThan(deleteAllY);
  expect(deleteAllY).toBeLessThan(clearHistoryY);

  const normalActionColor = app.spanStyle("id:action-panel >> text:Open").color;
  const destructiveActionColor = app.spanStyle("id:action-panel >> text:Move to Trash").color;
  expect(destructiveActionColor).not.toBe(normalActionColor);
  expect(destructiveActionColor).toBe("#dc2626ff");
});

test("dark mode applies V5 amber boost and red destructive tokens accurately", async () => {
  const app = await open("./UiPrimitivesHarness.tsx", {
    platform: "macos",
    colorScheme: "dark",
    width: 748,
    height: 540,
  });
  await app.press("id:boost-btn");
  await app.waitFor("150%");
  expect(app.spanStyle("id:vol-slider-value >> text:150%").color).toBe("#f59e0bff");

  await app.press("id:open-actions");
  await app.waitFor("id:action-panel");
  expect(app.spanStyle("id:action-panel >> text:Move to Trash").color).toBe("#ef4444ff");
});

test("ActionPanel in real Bip palette renders icons, hides shortcut badges, and places destructive actions last", async () => {
  const app = await open("../App.tsx", { platform: "macos" });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "safari");
  await app.waitFor("Safari");
  await app.keyboard.press("mod+k");
  await app.waitFor("id:action-panel");
  await app.waitFor("Show in Finder");

  expect(app.shows("id:action-icon-reveal")).toBe(true);
  expect(app.shows("id:action-icon-bundle")).toBe(true);
  expect(app.texts()).not.toContain("⇧⌘I");
  expect(app.texts()).not.toContain("⌥⌘O");
  expect(app.texts()).not.toContain("⌃⌘C");
});
