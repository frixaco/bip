import { expect, open, test } from "nsh/test";
import { columnAcross, fitCards } from "../src/state/cards";
import { limitLabel, limitStatus, remainingRingText, remainingText, resetTime } from "../src/state/limits";
import { activeAwakePreset } from "../src/state/power";

test("vertical navigation and swaps follow the center, not the card number", () => {
  expect(fitCards(["ai-usage/limits", "keep-awake"])).toEqual(["ai-usage/limits:8", "keep-awake:4"]);
  const split = fitCards(["clock", "ai-usage/limits", "now-playing"]);
  expect(split).toEqual(["clock:3", "ai-usage/limits:6", "now-playing:3"]);
  expect(columnAcross(["full:12"], 0, split)).toBe(1);
  expect(columnAcross(["small:3", "wide:9"], 1, ["left:3", "middle:3", "right:6"])).toBe(2);
  expect(columnAcross(split, 1, ["left:6", "right:6"])).toBe(0);
  expect(columnAcross(split, 2, ["full:12"])).toBe(0);
});

test("a named quota keeps its time window and never overstates remaining quota", () => {
  const limit = { name: "Extended language model 5h", used: 99.98, reset: 1893456000 };
  expect(limitLabel(limit, true)).toEqual({ label: "5h", detail: "<0.1%" });
  expect(limitLabel({ ...limit, used: 79.99 }, false).label).toBe("5h 20%");
  expect(limitLabel({ ...limit, used: 0.01 }, true).detail).toBe("99.9%");
  expect(limitLabel({ name: "7d", used: 0, reset: null }, false)).toEqual({ label: "7d 100%", detail: "Not started" });
  expect(limitLabel({ name: "7d", used: 100, reset: 1893456000 }, true)).toEqual({ label: "7d", detail: "0%" });
  expect(remainingRingText(0)).toBe("100%");
  expect(remainingRingText(0.4)).toBe("99%");
  expect(remainingText(0.4)).toBe("99.6%");
  expect(remainingRingText(0.01)).toBe("99%");
  expect(remainingRingText(99.5)).toBe("<1%");
  expect(remainingRingText(100)).toBe("0%");
  expect(resetTime(Number.NaN)).toBe("Not started");
});

test("usage errors give a short cause without exposing command output", () => {
  expect(limitStatus(new Error("codex timed out"))).toBe("Timed out");
  expect(limitStatus("No limits available. Check your antigravity login and plan.")).toBe("Check login");
  expect(limitStatus(new Error("Unexpected private diagnostic"))).toBe("Unavailable");
});

test("activeAwakePreset maps real kernel labels and countdowns to the matching duration chip", () => {
  expect(activeAwakePreset({ active: false, remaining: null, label: "Off" })).toBeNull();
  expect(activeAwakePreset({ active: true, remaining: null, label: "Until stopped" })).toBe("forever");
  expect(activeAwakePreset({ active: true, remaining: 6120, label: "1h 42m" }, "2h")).toBe("2h");
  expect(activeAwakePreset({ active: true, remaining: 3000, label: "50:00" }, "2h")).toBe("2h");
  expect(activeAwakePreset({ active: true, remaining: 1800, label: "30:00" })).toBe("30m");
  expect(activeAwakePreset({ active: true, remaining: 3600, label: "1h 00m" })).toBe("1h");
  expect(activeAwakePreset({ active: true, remaining: 6120, label: "1h 42m" })).toBe("2h");
  expect(activeAwakePreset({ active: true, remaining: 14400, label: "4h 00m" })).toBe("4h");
  expect(activeAwakePreset({ active: true, remaining: 28800, label: "8h 00m" })).toBeNull();
  expect(activeAwakePreset({ active: true, remaining: null, label: "2h" })).toBe("2h");
});

test("Keep Awake card disables +30m when Off, enables and extends when active, and renders chips without clipping", async () => {
  const powerCalls: Array<{ method: string; value?: string }> = [];
  let status = {
    active: false, paused: false, source: "", remaining: null as number | null, label: "Off",
    lid: false, lidReady: false, withheld: false, accessibility: false,
  };
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { values: {}, bindings: [], sources: {} },
        "Bip.request": (req: { method: string; value?: string }) => {
          if (req.method === "power.status") return status;
          if (req.method.startsWith("power.")) {
            powerCalls.push({ method: req.method, value: req.value });
            if (req.method === "power.start" && req.value === "2h") {
              status = { ...status, active: true, source: "Manual", remaining: 6120, label: "1h 42m" };
            } else if (req.method === "power.extend" && req.value === "30m") {
              status = { ...status, active: true, source: "Manual", remaining: 7920, label: "2h 12m" };
            } else if (req.method === "power.start" && req.value === "forever") {
              status = { ...status, active: true, source: "Manual", remaining: null, label: "Until stopped" };
            } else if (req.method === "power.toggle") {
              status = { ...status, active: !status.active, source: status.active ? "" : "Manual", remaining: null, label: status.active ? "Off" : "Until stopped" };
            }
            return status;
          }
          return null;
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.waitFor("id:widget-keep-awake-extend");

  // Layout verification at default keep-awake:4 span — no chip should clip.
  const cardBox = app.layout("id:widget-keep-awake")!;
  const chipIds = [
    "id:widget-keep-awake-30m",
    "id:widget-keep-awake-1h",
    "id:widget-keep-awake-2h",
    "id:widget-keep-awake-4h",
    "id:widget-keep-awake-forever",
    "id:widget-keep-awake-extend",
  ];
  for (const id of chipIds) {
    const box = app.layout(id)!;
    expect(box.clipped || box.hidden).toBe(false);
    expect(box.x + box.width <= cardBox.x + cardBox.width + 1).toBe(true);
  }

  // While Off, +30m is disabled and does not call power.extend or power.start.
  let blocked = false;
  try {
    await app.press("id:widget-keep-awake-extend");
  } catch (e) {
    blocked = String(e).includes("disabled");
  }
  expect(blocked).toBe(true);
  expect(powerCalls).toEqual([]);

  // Starting 2h activates Keep Awake and enables +30m extension.
  await app.press("id:widget-keep-awake-2h");
  await app.waitFor("1h 42m");
  expect(powerCalls).toEqual([{ method: "power.start", value: "2h" }]);

  await app.press("id:widget-keep-awake-extend");
  await app.waitFor("2h 12m");
  expect(powerCalls).toEqual([
    { method: "power.start", value: "2h" },
    { method: "power.extend", value: "30m" },
  ]);
});
