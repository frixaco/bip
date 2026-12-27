import { expect, open, test } from "nsh/test";
import { columnAcross, fitCards, moveWidget, resizeRowContinuous, resizeWidgetInRow, toggleWidget } from "../src/state/cards";
import { activeAwakePreset } from "../src/state/power";

test("vertical navigation and swaps follow the center, not the card number", () => {
  expect(fitCards(["ai-usage/limits", "keep-awake"])).toEqual(["ai-usage/limits:8", "keep-awake:4"]);
  const split = fitCards(["clock", "ai-usage/limits", "now-playing"]);
  expect(split).toEqual(["clock:3", "ai-usage/limits:6", "now-playing:3"]);
  expect(columnAcross(["full:12"], 0, split)).toBe(1);
  expect(columnAcross(["small:3", "wide:9"], 1, ["left:3", "middle:3", "right:6"])).toBe(2);
  expect(columnAcross(split, 1, ["left:6", "right:6"])).toBe(0);
  expect(columnAcross(split, 2, ["full:12"])).toBe(0);

  // Dynamic edge-resize: split-pane glide on full row + open-grid expansion on partial row.
  expect(resizeWidgetInRow([["ai-usage/limits:8", "keep-awake:4"]], 0, 0, 6))
    .toEqual([["ai-usage/limits:6", "keep-awake:6"]]);
  expect(resizeWidgetInRow([["ai-usage/limits:8", "keep-awake:4"]], 0, 0, 11))
    .toEqual([["ai-usage/limits:9", "keep-awake:3"]]);
  expect(resizeWidgetInRow([["ai-usage/limits:8", "keep-awake:4"], ["amp/threads:6"]], 1, 0, 9))
    .toEqual([["ai-usage/limits:8", "keep-awake:4"], ["amp/threads:9"]]);
  expect(resizeWidgetInRow([["amp/threads:6"]], 0, 0, 2))
    .toEqual([["amp/threads:3"]]);
  // Continuous 60fps resize math preserves row sum and clamps smoothly to [3, 9].
  const smooth = resizeRowContinuous([{ id: "ai-usage/limits", span: 8 }, { id: "keep-awake", span: 4 }], 0, 6.4);
  expect(Math.abs(smooth[0] - 6.4) < 1e-6).toBe(true);
  expect(Math.abs(smooth[1] - 5.6) < 1e-6).toBe(true);
  expect(resizeRowContinuous([{ id: "ai-usage/limits", span: 8 }, { id: "keep-awake", span: 4 }], 0, 11))
    .toEqual([9, 3]);

  // Drag reorder within a row and across rows.
  expect(moveWidget([["ai-usage/limits:8", "keep-awake:4"]], 0, 1, 0, 0))
    .toEqual([["keep-awake:4", "ai-usage/limits:8"]]);
  expect(moveWidget([["ai-usage/limits:8", "keep-awake:4"]], 0, 1, 1, 0))
    .toEqual([["ai-usage/limits:8"], ["keep-awake:4"]]);

  // Toggle widget on starts Row 2 with preferred span when Row 1 is full, and off drops empty Row 2.
  expect(toggleWidget([["ai-usage/limits:8", "keep-awake:4"]], "amp/threads", true, 6))
    .toEqual([["ai-usage/limits:8", "keep-awake:4"], ["amp/threads:6"]]);
  expect(toggleWidget([["ai-usage/limits:8", "keep-awake:4"], ["amp/threads:6"]], "amp/threads", false, 6))
    .toEqual([["ai-usage/limits:8", "keep-awake:4"]]);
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

test("extension launcher card mounts via ExtensionSurface in App and pushes dynamic ⌘K card actions + shortcuts", async () => {
  const triggered: Array<{ widget: string; actionId: string }> = [];

  const app = await open("../App.tsx", {
    platform: "macos",
    host: {},
    modules: {
      "bip-native": {
        "Bip.start": { values: {}, bindings: [], sources: {} },
        "Extensions.list": () => [],
        "Extensions.triggerCardAction": (widget: string, actionId: string) => {
          triggered.push({ widget, actionId });
        },
      },
    },
  });

  await app.waitFor("Suggestions");
  await app.waitFor("id:widget-ai-usage/limits");

  await app.host.send("launcher-event", {
    kind: "card-actions",
    widget: "ai-usage/limits",
    actions: [
      { id: "codex", label: "Open Codex Usage", shortcut: "mod+1" },
      { id: "antigravity", label: "Open Antigravity Usage", shortcut: "mod+2" },
      { id: "refresh", label: "Refresh AI Limits", shortcut: "mod+r" },
    ],
  });

  // Select the extension card and open ⌘K Action Panel.
  await app.keyboard.press("up");
  await app.keyboard.press("mod+k");
  await app.waitFor("Open Codex Usage");
  expect(app.texts()).toContain("Open Antigravity Usage");
  expect(app.texts()).toContain("Refresh AI Limits");

  // Trigger an action directly from the ⌘K panel.
  await app.press("Refresh AI Limits");
  await app.waitUntil(() => triggered.length === 1);
  expect(triggered).toEqual([{ widget: "ai-usage/limits", actionId: "refresh" }]);

  // Pressing mod+2 while the card is selected triggers Antigravity directly.
  await app.keyboard.press("mod+2");
  await app.waitUntil(() => triggered.length === 2);
  expect(triggered[1]).toEqual({ widget: "ai-usage/limits", actionId: "antigravity" });

  // Pressing Enter while the card is selected triggers its primary action.
  await app.keyboard.press("enter");
  await app.waitUntil(() => triggered.length === 3);
  expect(triggered[2]).toEqual({ widget: "ai-usage/limits", actionId: "codex" });
});
