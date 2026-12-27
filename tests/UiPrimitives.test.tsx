import { expect, open, test } from "nsh/test";
import { Path2D } from "nsh";
import { ICON_NAMES, ICON_PATHS } from "../src/ui/Icons";
import { DEFAULT_SHORTCUTS, LENSES } from "../src/ui/Controls";
import { commands } from "../src/state/commands";
import { actionIcon, isDestructiveAction, orderActions } from "../src/ui";
import { SAFARI_ROW, openApp } from "./helpers";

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

test("Icon catalog defines all 52 required vector icons with valid Path2D syntax and LensStrip defines exactly 5 lenses", () => {
  for (const name of EXPECTED_ICONS) {
    expect(ICON_NAMES).toContain(name);
  }
  expect(ICON_NAMES.length).toBeGreaterThanOrEqual(52);
  for (const name of ICON_NAMES) {
    const paths = ICON_PATHS[name];
    expect(paths.length).toBeGreaterThan(0);
    for (const d of paths) {
      expect(() => new Path2D(d)).not.toThrow();
    }
  }
  expect(LENSES.map(l => l.label)).toEqual(["All", "Clipboard", "Mixer", "Files", "Servers"]);
  expect(DEFAULT_SHORTCUTS.length).toBeGreaterThan(0);
});

test("action icon mapping, shortcut stripping, and destructive ordering cover every Bip action id", () => {
  expect(actionIcon("copy")).toBe("copy");
  expect(actionIcon("copy-raw")).toBe("hash");
  expect(actionIcon("unformatted")).toBe("hash");
  expect(actionIcon("paste")).toBe("paste");
  expect(actionIcon("keep")).toBe("paste");
  expect(actionIcon("paste-plain")).toBe("hash");
  expect(actionIcon("paste-png")).toBe("image");
  expect(actionIcon("copy-image-text")).toBe("copy");
  expect(actionIcon("rename")).toBe("edit");
  expect(actionIcon("filter")).toBe("sliders");
  expect(actionIcon("disable")).toBe("power");
  expect(actionIcon("enable")).toBe("play");
  expect(actionIcon("permissions")).toBe("gear");
  expect(actionIcon("request")).toBe("unlock");
  expect(actionIcon("paste-tone")).toBe("palette");
  expect(actionIcon("copy-tone")).toBe("palette");
  expect(actionIcon("code")).toBe("hash");
  expect(actionIcon("keywords")).toBe("edit");
  expect(actionIcon("globe")).toBe("globe");
  expect(actionIcon("pause")).toBe("stop");
  expect(actionIcon("previous")).toBe("arrow-left");
  expect(actionIcon("extend")).toBe("plus");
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

  // Every command defined in src/state/commands.ts must map to an explicit icon (never fallback chevron-right).
  for (const id of Object.keys(commands)) {
    expect(actionIcon(id)).not.toBe("chevron-right");
  }

  for (const id of ["trash", "uninstall", "delete", "delete-all", "delete-link", "range", "force-quit", "clear-history", "remove"]) {
    expect(isDestructiveAction(id)).toBe(true);
    expect(actionIcon(id)).toBe("trash");
  }

  const ordered = orderActions([
    { id: "open", label: "Open", shortcut: "enter" },
    { id: "trash", label: "Move to Trash", shortcut: "ctrl+x" },
    { id: "copy", label: "Copy", shortcut: "mod+c" },
    { id: "range", label: "Delete Entries…" },
    { id: "clear-history", label: "Clear History", shortcut: "shift+mod+backspace" },
    { id: "pin", label: "Pin", shortcut: "mod+p" },
  ]);
  expect(ordered.map(i => i.id)).toEqual(["open", "copy", "pin", "trash", "range", "clear-history"]);
  expect(ordered.every(i => i.shortcut === undefined)).toBe(true);
});

test("Icon, Ring, LensStrip, Toggle, Dropdown, VolumeSlider, ConfigGear, HelpButton, DialogBox, Toast, and ActionPanel render and behave per spec", async () => {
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
  expect(app.accessibility("id:ring-zero")?.label).toBe("0%");
  expect(app.accessibility("id:ring-over")?.label).toBe("100% remaining");
  expect(app.accessibility("id:ring-negative")?.label).toBe("0% remaining");
  expect(app.accessibility("id:ring-tiny-nan")?.label).toBe("0% remaining");
  expect(app.layout("id:ring-tiny-nan")?.width).toBe(6);
  expect(app.layout("id:ring-empty-size")?.width ?? 0).toBe(0);

  // 2. LensStrip: 5 lenses, no tab keycap, zero layout shift on switch
  expect(app.shows("id:lens-all")).toBe(true);
  expect(app.shows("id:lens-clipboard")).toBe(true);
  expect(app.shows("id:lens-mixer")).toBe(true);
  expect(app.shows("id:lens-files")).toBe(true);
  expect(app.shows("id:lens-servers")).toBe(true);
  expect(app.texts()).not.toContain("⇥");
  expect(app.texts()).not.toContain("[⇥]");
  const serversXBefore = app.layout("id:lens-servers")!.x;
  await app.press("id:lens-mixer");
  await app.waitFor("Active lens: mixer");
  expect(app.accessibility("id:lens-mixer")?.selected).toBe(true);
  expect(app.accessibility("id:lens-all")?.selected).toBe(false);
  expect(app.layout("id:lens-servers")!.x).toBe(serversXBefore);

  // 3. Toggle switches state
  expect(app.texts()).toContain("Toggle: off");
  await app.press("id:toggle-demo");
  await app.waitFor("Toggle: on");

  // 4. Dropdown opens, selects by click, and supports keyboard navigation (ArrowDown + Enter)
  expect(app.texts()).toContain("Output: speakers");
  await app.press("id:output-dropdown");
  await app.waitFor("AirPods Pro");
  await app.press("AirPods Pro");
  await app.waitFor("Output: airpods");
  await app.press("id:output-dropdown");
  await app.waitFor("Studio Display");
  await app.keyboard.press("down");
  await app.keyboard.press("enter");
  await app.waitFor("Output: studio");

  // 5. VolumeSlider has centered 100% notch, switches to amber boost >100%, handles muted & NaN safely
  expect(app.shows("id:vol-slider-notch")).toBe(true);
  const sliderBox = app.layout("id:vol-slider")!;
  const notchBox = app.layout("id:vol-slider-notch")!;
  expect(Math.abs((notchBox.x + notchBox.width / 2) - (sliderBox.x + sliderBox.width / 2))).toBeLessThanOrEqual(2);
  expect(app.texts()).toContain("80%");
  const normalColor = app.spanStyle("id:vol-slider-value >> text:80%").color;
  await app.press("id:boost-btn");
  await app.waitFor("150%");
  const boostColor = app.spanStyle("id:vol-slider-value >> text:150%").color;
  expect(boostColor).not.toBe(normalColor);
  // Muted state suppresses amber boost tone
  await app.press("id:mute-btn");
  await app.waitUntil(() => app.spanStyle("id:vol-slider-value >> text:150%").color !== boostColor);
  await app.press("id:mute-btn");
  // Non-finite NaN clamps safely to 0%
  await app.press("id:nan-btn");
  await app.waitFor("0%");
  expect(app.texts()).not.toContain("NaN%");
  await app.press("id:normal-btn");
  await app.waitFor("60%");

  // 6. ConfigGear shows no inline TOML path text, and reveals tooltip on hover
  expect(app.texts().some(t => t.includes("config.toml") || t.includes("mac.toml"))).toBe(false);
  expect(app.accessibility("id:gear-standalone")?.label).toBe("Can be configured in ~/.config/bip/hosts/mac.toml");
  await app.hover("id:gear-standalone");
  await app.clock!.runFor(300);
  await app.waitFor("Can be configured in ~/.config/bip/hosts/mac.toml");

  // 7. HelpButton toggles ShortcutsPopover even when onOpenChange is set uncontrolled, and closes on Escape
  expect(app.shows("id:shortcuts-popover")).toBe(false);
  await app.press("id:help-btn");
  await app.waitFor("id:shortcuts-popover");
  expect(app.texts()).toContain("Keyboard Shortcuts");
  expect(app.texts()).toContain("Actions menu");
  expect(app.texts()).toContain("Help events: 1");
  await app.press("id:shortcuts-close");
  await app.waitUntil(() => !app.shows("id:shortcuts-popover"));
  await app.press("id:help-btn");
  await app.waitFor("id:shortcuts-popover");
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.shows("id:shortcuts-popover"));

  // 8. Toast action + dismiss, and DialogBox confirm + Escape cancel
  expect(app.texts()).toContain("Config reloaded");
  await app.press("id:toast-demo-action");
  await app.waitFor("Last: toast-undo");
  await app.press("id:toast-demo-dismiss");
  await app.waitUntil(() => !app.shows("id:toast-demo"));

  await app.press("id:open-dialog");
  await app.waitFor("Run Script?");
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.texts().includes("Run Script?"));

  await app.press("id:open-dialog");
  await app.waitFor("Run Script?");
  await app.press("id:dialog-confirm");
  await app.waitFor("Last: confirmed");

  // 9. ActionPanel: NO shortcut labels rendered, icons rendered, destructive actions sorted last in red,
  //    search filter + Clear filter + Escape behavior work cleanly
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
  expect(destructiveActionColor).toBeTruthy();
  expect(destructiveActionColor).not.toBe(normalActionColor);

  // Filter to no match -> shows "No actions" + "Clear filter" button; clicking clears and restores rows
  await app.type("id:action-panel", "zzzznotanaction");
  await app.waitFor("No actions");
  expect(app.shows("id:clear-actions")).toBe(true);
  await app.press("id:clear-actions");
  await app.waitFor("id:action-label-open");

  // Escape closes ActionPanel when query is empty
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.shows("id:action-panel"));

  // Empty ActionPanel (no items, empty query) must NOT show a spurious "Clear filter" button
  await app.press("id:open-empty-actions");
  await app.waitFor("id:action-panel");
  expect(app.texts()).toContain("No actions");
  expect(app.shows("id:clear-actions")).toBe(false);
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.shows("id:action-panel"));
});

test("dark mode applies distinct boost and destructive semantic tokens", async () => {
  const app = await open("./UiPrimitivesHarness.tsx", {
    platform: "macos",
    colorScheme: "dark",
    width: 748,
    height: 540,
  });
  const normalVolColor = app.spanStyle("id:vol-slider-value >> text:80%").color;
  await app.press("id:boost-btn");
  await app.waitFor("150%");
  const boostedVolColor = app.spanStyle("id:vol-slider-value >> text:150%").color;
  expect(boostedVolColor).toBeTruthy();
  expect(boostedVolColor).not.toBe(normalVolColor);

  await app.press("id:open-actions");
  await app.waitFor("id:action-panel");
  const normalActionColor = app.spanStyle("id:action-panel >> text:Open").color;
  const destructiveColor = app.spanStyle("id:action-panel >> text:Move to Trash").color;
  expect(destructiveColor).toBeTruthy();
  expect(destructiveColor).not.toBe(normalActionColor);
});

test("ActionPanel in Bip palette renders icons, hides shortcut badges, and places destructive actions last", async () => {
  const app = await openApp({
    bipNative: {
      "Bip.search": [SAFARI_ROW],
    },
  });
  await app.waitFor("Suggestions");
  await app.type("id:palette", "safari");
  await app.waitFor("Safari");
  await app.keyboard.press("mod+k");
  await app.waitFor("id:action-panel");
  await app.waitFor("Show in Finder");

  expect(app.shows("id:action-icon-reveal")).toBe(true);
  expect(app.shows("id:action-icon-bundle")).toBe(true);
  expect(app.shows("id:action-icon-uninstall")).toBe(true);
  expect(app.texts()).not.toContain("⇧⌘I");
  expect(app.texts()).not.toContain("⌥⌘O");
  expect(app.texts()).not.toContain("⌃⌘C");

  // Destructive actions must sort below standard actions.
  const revealY = app.layout("id:action-label-reveal")!.y;
  const bundleY = app.layout("id:action-label-bundle")!.y;
  const uninstallY = app.layout("id:action-label-uninstall")!.y;
  expect(revealY).toBeLessThan(uninstallY);
  expect(bundleY).toBeLessThan(uninstallY);
});
