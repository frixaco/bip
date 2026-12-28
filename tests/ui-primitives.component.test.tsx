import { describe, expect, test } from "nsh/test";
import { advance, find, findGone, openHarness } from "./harness/app";

describe("UI primitives", () => {
  test("Icon, Ring, LensStrip, Toggle, Dropdown, VolumeSlider, ConfigGear, HelpButton, DialogBox, Toast, and ActionPanel behave per spec", async () => {
    const app = await openHarness("./harness/ui-primitives.tsx", {
      width: 748,
      height: 540,
    });
    await find(app, "Active lens: all");

    // Icon and Ring layout + clamped accessible labels
    const iconBox = app.layout("label:Search icon demo");
    expect(iconBox?.width).toBe(16);
    expect(iconBox?.height).toBe(16);

    const ringBox = app.layout("label:Quota ring");
    expect(ringBox?.width).toBe(36);
    expect(ringBox?.height).toBe(36);
    expect(app.texts()).toContain("72%");

    expect(app.shows("label:12% remaining")).toBe(true);
    expect(app.shows("label:0%")).toBe(true);
    expect(app.shows("label:100% remaining")).toBe(true);
    expect(app.count("label:0% remaining")).toBe(2);
    expect(app.layout("label:100% remaining")?.width).toBe(24);
    expect(app.shows("label:50% remaining")).toBe(false);

    // LensStrip: 5 tabs, no Tab keycap glyphs, no horizontal shift on selection
    for (const label of ["All", "Clipboard", "Mixer", "Files", "Servers"]) {
      expect(app.shows(`role:tab[${label}]`)).toBe(true);
    }
    expect(app.texts().some(t => t.includes("⇥"))).toBe(false);

    const serversBefore = app.layout("role:tab[Servers]");
    await app.press("role:tab[Mixer]");
    expect(app.texts()).toContain("Active lens: mixer");
    expect(app.accessibility("role:tab[Mixer]")?.selected).toBe(true);
    expect(app.accessibility("role:tab[All]")?.selected).toBe(false);
    expect(app.layout("role:tab[Servers]")?.x).toBe(serversBefore?.x);

    // Toggle
    expect(app.texts()).toContain("Toggle: off");
    await app.press("label:Enable feature");
    expect(app.texts()).toContain("Toggle: on");

    // Dropdown (mouse + keyboard)
    expect(app.texts()).toContain("Output: speakers");
    await app.press("label:Output device");
    await app.press("AirPods Pro");
    expect(app.texts()).toContain("Output: airpods");
    await app.press("label:Output device");
    await app.keyboard.press("down");
    await app.keyboard.press("enter");
    expect(app.texts()).toContain("Output: studio");

    // VolumeSlider: 100% notch centered, boost color, mute overrides boost, NaN clamps to 0%
    const sliderBox = app.layout("label:App volume track");
    const notchBox = app.layout("label:App volume 100% mark");
    expect(sliderBox).not.toBeNull();
    expect(notchBox).not.toBeNull();
    const sliderMid = sliderBox!.x + sliderBox!.width / 2;
    const notchMid = notchBox!.x + notchBox!.width / 2;
    expect(Math.abs(sliderMid - notchMid)).toBeLessThanOrEqual(2);

    const normalColor = app.spanStyle("label:App volume value >> text:80%").color;
    await app.press("Set 150%");
    const boostColor = app.spanStyle("label:App volume value >> text:150%").color;
    expect(boostColor).toBeTruthy();
    expect(boostColor).not.toBe(normalColor);

    await app.press("Toggle Mute");
    const mutedColor = app.spanStyle("label:App volume value >> text:150%").color;
    expect(mutedColor).not.toBe(boostColor);
    await app.press("Toggle Mute");

    await app.press("Set NaN");
    expect(app.texts("label:App volume value")).toEqual(["0%"]);
    expect(app.texts().some(t => t.includes("NaN%"))).toBe(false);

    await app.press("Set 60%");
    expect(app.texts()).toContain("60%");

    // ConfigGear: zero inline TOML paths, tooltip appears on hover after delay
    expect(app.texts().some(t => t.includes("config.toml") || t.includes("mac.toml"))).toBe(false);
    const gearLabel = "Can be configured in ~/.config/bip/hosts/mac.toml";
    expect(app.accessibility(`label:${gearLabel}`)?.name).toBe(gearLabel);
    await app.hover(`label:${gearLabel}`);
    await advance(app, 300);
    expect(app.texts()).toContain(gearLabel);

    // HelpButton & ShortcutsPopover
    expect(app.shows("role:region[Keyboard Shortcuts]")).toBe(false);
    await app.press("label:Keyboard shortcuts");
    await find(app, "role:region[Keyboard Shortcuts]");
    expect(app.texts()).toContain("Actions menu");
    expect(app.texts()).toContain("Help events: 1");
    await app.press("label:Close shortcuts");
    await findGone(app, "role:region[Keyboard Shortcuts]");
    await app.press("label:Keyboard shortcuts");
    await find(app, "role:region[Keyboard Shortcuts]");
    await app.keyboard.press("escape");
    await findGone(app, "role:region[Keyboard Shortcuts]");

    // Toast & DialogBox
    expect(app.texts()).toContain("Config reloaded");
    await app.press("Undo");
    expect(app.texts()).toContain("Last: toast-undo");
    await app.press("label:Dismiss notification");
    expect(app.texts()).not.toContain("Config reloaded");

    await app.press("Open Dialog");
    await find(app, "Run Script?");
    await app.keyboard.press("escape");
    await findGone(app, "Run Script?");
    await app.press("Open Dialog");
    await find(app, "Run Script?");
    await app.press("Run Once");
    await findGone(app, "Run Script?");
    expect(app.texts()).toContain("Last: confirmed");

    // ActionPanel: icons, no shortcut badges, destructive items last & styled distinctly
    await app.press("Open Actions");
    await find(app, "label:Actions");
    for (const badge of ["⌘C", "⌥⌘C", "⌘Y", "⌃X", "⌘P"]) {
      expect(app.texts()).not.toContain(badge);
    }
    for (const icon of ["Open icon", "Copy Answer icon", "Copy Unformatted icon", "Quick Look icon", "Move to Trash icon", "Clear History icon"]) {
      expect(app.shows(`label:${icon}`)).toBe(true);
    }

    const openY = app.layout("label:Actions >> text:Open")!.y;
    const pinY = app.layout("label:Actions >> text:Pin Item")!.y;
    const trashY = app.layout("label:Actions >> text:Move to Trash")!.y;
    const deleteAllY = app.layout("label:Actions >> text:Delete All")!.y;
    const clearY = app.layout("label:Actions >> text:Clear History")!.y;
    expect(openY).toBeLessThan(pinY);
    expect(pinY).toBeLessThan(trashY);
    expect(trashY).toBeLessThan(deleteAllY);
    expect(deleteAllY).toBeLessThan(clearY);

    const normalActionColor = app.spanStyle("label:Actions >> text:Open").color;
    const destructiveActionColor = app.spanStyle("label:Actions >> text:Move to Trash").color;
    expect(destructiveActionColor).toBeTruthy();
    expect(destructiveActionColor).not.toBe(normalActionColor);

    await app.type("label:Search actions", "zzzznotanaction");
    await find(app, "No actions");
    expect(app.shows("label:Clear filter")).toBe(true);
    await app.press("label:Clear filter");
    await find(app, "label:Actions >> text:Open");
    await app.keyboard.press("escape");
    await findGone(app, "label:Actions");

    // Empty ActionPanel shows "No actions" without a spurious "Clear filter" button
    await app.press("Empty Actions");
    await find(app, "No actions");
    expect(app.shows("label:Clear filter")).toBe(false);
    await app.keyboard.press("escape");
    await findGone(app, "label:Actions");
  });

  test("dark mode applies distinct boost and destructive semantic tokens", async () => {
    const app = await openHarness("./harness/ui-primitives.tsx", {
      width: 748,
      height: 540,
      colorScheme: "dark",
    });
    await find(app, "Active lens: all");

    const normalVol = app.spanStyle("label:App volume value >> text:80%").color;
    await app.press("Set 150%");
    const boostVol = app.spanStyle("label:App volume value >> text:150%").color;
    expect(boostVol).toBeTruthy();
    expect(boostVol).not.toBe(normalVol);

    await app.press("Open Actions");
    await find(app, "label:Actions");
    const normalAction = app.spanStyle("label:Actions >> text:Open").color;
    const dangerAction = app.spanStyle("label:Actions >> text:Move to Trash").color;
    expect(dangerAction).toBeTruthy();
    expect(dangerAction).not.toBe(normalAction);
  });
});
