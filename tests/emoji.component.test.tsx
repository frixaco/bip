import { describe, expect, test } from "nsh/test";
import { advance, find, findGone, openHarness } from "./harness/app";

function openEmoji(storage?: Record<string, string>) {
  return openHarness("./harness/feature-views.tsx", {
    width: 748,
    height: 476,
    storage: { "harness.tab": "emoji", ...(storage ?? {}) },
  });
}

describe("Emoji picker component", () => {
  test("short final row is reachable and Up returns to the original column", async () => {
    const app = await openEmoji();
    await find(app, "label:grinning face");

    await app.type("label:Search emoji", "cat");
    await find(app, "label:cat face");
    await app.hover("label:cat face");
    expect(app.texts()).toContain("cat face");

    await app.keyboard.press("down");
    expect(app.accessibility("label:Japanese “application” button")?.selected).toBe(true);

    await app.keyboard.press("up");
    expect(app.texts()).toContain("cat face");

    await app.keyboard.press("left");
    expect(app.texts()).toContain("pouting cat");
    await app.hover("label:pouting cat");
    await advance(app, 20);
    await app.hover("label:cat face");
    expect(app.texts()).toContain("cat face");
  });

  test("pinning keeps selection, unpinning scrolls back into view, and custom keywords save and delete", async () => {
    const app = await openEmoji();
    await find(app, "label:grinning face");

    await app.hover("label:grinning face");
    await app.hover("label:Search emoji");
    await app.keyboard.press("mod+.");
    await find(app, "Pinned · grinning face");

    for (let i = 0; i < 8; i++) {
      await app.keyboard.press("down");
    }
    await find(app, "slightly frowning face");

    await app.keyboard.press("mod+.");
    await find(app, "Pinned · slightly frowning face");
    expect(app.shows("label:slightly frowning face, pinned")).toBe(true);

    await app.keyboard.press("mod+.");
    await find(app, "text:slightly frowning face");
    expect(app.layout("label:slightly frowning face")?.clipped).toBe(false);

    // Save custom keyword
    await app.keyboard.press("mod+e");
    await find(app, "label:Keywords");
    await app.type("label:Keywords", "dejected");
    await app.press("Save");
    await findGone(app, "label:Set emoji keywords");
    expect(app.texts()).toContain("slightly frowning face");

    await app.type("label:Search emoji", "dejected");
    await find(app, "label:slightly frowning face");

    // Clear custom keyword via submit and restore initial unpinned state for test isolation
    await app.keyboard.press("mod+e");
    await find(app, "label:Keywords");
    expect(app.value("label:Keywords")).toBe("dejected");
    await app.clear("label:Keywords");
    await app.submit("label:Keywords");
    await find(app, "No results");

    await app.clear("label:Search emoji");
    await find(app, "label:grinning face, pinned");
    await app.hover("label:grinning face, pinned");
    await app.keyboard.press("mod+.");
    await find(app, "label:grinning face");
  });

  test("clearing a miss restores search focus and skin tone submenu identifies Copy vs Paste", async () => {
    const app = await openEmoji();
    await find(app, "label:grinning face");

    await app.type("label:Search emoji", "zzqvvzzqvv");
    await find(app, "No results");
    await app.press("label:Clear search");
    await app.keyboard.press("t");
    expect(app.value("label:Search emoji")).toBe("t");

    await app.type("label:Search emoji", "humbs up");
    await find(app, "text:thumbs up");

    await app.keyboard.press("mod+k");
    await find(app, "Copy with Skin Tone…");
    await app.press("Copy with Skin Tone…");
    await find(app, "Copy with Skin Tone · thumbs up");
    expect(app.texts()).toContain("👍🏽  Medium");

    await app.keyboard.press("escape");
    await find(app, "Paste with Skin Tone…");
    await app.press("Paste with Skin Tone…");
    await find(app, "Paste with Skin Tone · thumbs up");

    await app.keyboard.press("mod+k");
    expect(app.shows("label:Actions")).toBe(false);
    expect(app.value("label:Search emoji")).toBe("thumbs up");
  });

  test("preferred skin tone persists across remount and launch and previews in grid", async () => {
    const app = await openEmoji({ "bip.emoji.skinTone": "2" });
    await find(app, "label:grinning face");

    await app.type("label:Search emoji", "thumbs up");
    await find(app, "👍🏽");
    expect(app.texts()).toContain("Medium");
    expect(app.texts()).not.toContain("•");

    await app.press("label:Skin tone");
    await app.press("Dark");
    await find(app, "👍🏿");
    expect(app.storage()["bip.emoji.skinTone"]).toBe("4");

    // First Escape clears search; second Escape triggers back
    await app.keyboard.press("escape");
    expect(app.value("label:Search emoji")).toBe("");
    await app.keyboard.press("escape");
    expect(app.texts("label:Harness event")).toEqual(["emoji:back"]);

    // Remount Emoji via tab switch retains Dark tone
    await app.press("Tab Clipboard");
    await app.press("Tab Emoji");
    await find(app, "label:grinning face");
    await app.type("label:Search emoji", "thumbs up");
    await find(app, "👍🏿");
    expect(app.texts()).toContain("Dark");

    // Cancelling keyword editor restores search focus so Escape clears input
    await app.keyboard.press("mod+e");
    await find(app, "label:Set emoji keywords");
    await app.press("Cancel");
    await findGone(app, "label:Set emoji keywords");
    await app.keyboard.press("escape");
    expect(app.value("label:Search emoji")).toBe("");
  });
});
