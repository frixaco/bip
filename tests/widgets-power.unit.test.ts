import { describe, expect, test } from "nsh/test";
import {
  columnAcross,
  fitCards,
  moveWidget,
  resizeRowContinuous,
  resizeWidgetInRow,
  toggleWidget,
} from "../src/state/cards";
import { activeAwakePreset } from "../src/state/power";

describe("widget grid layout", () => {
  test("fitCards, columnAcross, resize, move, and toggle preserve 12-column invariants", () => {
    expect(fitCards(["ai-usage/limits", "keep-awake"])).toEqual([
      "ai-usage/limits:8",
      "keep-awake:4",
    ]);
    expect(fitCards(["clock", "ai-usage/limits", "now-playing"])).toEqual([
      "clock:3",
      "ai-usage/limits:6",
      "now-playing:3",
    ]);

    const split = ["a:4", "b:4", "c:4"];
    expect(columnAcross(["full:12"], 0, split)).toBe(1);
    expect(columnAcross(["small:3", "wide:9"], 1, ["left:3", "middle:3", "right:6"])).toBe(2);
    expect(columnAcross(split, 1, ["left:6", "right:6"])).toBe(0);
    expect(columnAcross(split, 2, ["full:12"])).toBe(0);

    expect(resizeWidgetInRow([["ai-usage/limits:8", "keep-awake:4"]], 0, 0, 6)).toEqual([
      ["ai-usage/limits:6", "keep-awake:6"],
    ]);
    expect(resizeWidgetInRow([["ai-usage/limits:8", "keep-awake:4"]], 0, 0, 11)).toEqual([
      ["ai-usage/limits:9", "keep-awake:3"],
    ]);
    expect(
      resizeWidgetInRow([["ai-usage/limits:8", "keep-awake:4"], ["amp/threads:6"]], 1, 0, 9),
    ).toEqual([["ai-usage/limits:8", "keep-awake:4"], ["amp/threads:9"]]);
    expect(resizeWidgetInRow([["amp/threads:6"]], 0, 0, 2)).toEqual([["amp/threads:3"]]);

    const smooth = resizeRowContinuous(
      [{ id: "ai-usage/limits", span: 8 }, { id: "keep-awake", span: 4 }],
      0,
      6.4,
    );
    expect(Math.abs(smooth[0] - 6.4)).toBeLessThan(1e-6);
    expect(Math.abs(smooth[1] - 5.6)).toBeLessThan(1e-6);
    expect(
      resizeRowContinuous(
        [{ id: "ai-usage/limits", span: 8 }, { id: "keep-awake", span: 4 }],
        0,
        11,
      ),
    ).toEqual([9, 3]);

    expect(moveWidget([["ai-usage/limits:8", "keep-awake:4"]], 0, 1, 0, 0)).toEqual([
      ["keep-awake:4", "ai-usage/limits:8"],
    ]);
    expect(moveWidget([["ai-usage/limits:8", "keep-awake:4"]], 0, 1, 1, 0)).toEqual([
      ["ai-usage/limits:8"],
      ["keep-awake:4"],
    ]);

    const added = toggleWidget([["ai-usage/limits:8", "keep-awake:4"]], "amp/threads", true, 6);
    expect(added).toEqual([["ai-usage/limits:8", "keep-awake:4"], ["amp/threads:6"]]);
    expect(toggleWidget(added!, "amp/threads", false)).toEqual([
      ["ai-usage/limits:8", "keep-awake:4"],
    ]);
  });
});

describe("Keep Awake preset mapping", () => {
  test("activeAwakePreset maps kernel labels, countdowns, and chosen presets", () => {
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
});
