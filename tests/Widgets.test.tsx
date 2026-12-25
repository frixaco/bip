import { expect, test } from "nsh/test";
import { columnAcross, fitCards } from "../src/state/cards";
import { limitLabel, limitStatus, remainingRingText } from "../src/state/limits";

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
  expect(remainingRingText(0.01)).toBe("99%");
  expect(remainingRingText(99.5)).toBe("<1%");
  expect(remainingRingText(100)).toBe("0%");
});

test("usage errors give a short cause without exposing command output", () => {
  expect(limitStatus(new Error("codex timed out"))).toBe("Timed out");
  expect(limitStatus("No limits available. Check your antigravity login and plan.")).toBe("Check login");
  expect(limitStatus(new Error("Unexpected private diagnostic"))).toBe("Unavailable");
});
