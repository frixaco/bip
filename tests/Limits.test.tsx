import { expect, open, test } from "nsh/test";
import {
  formatRemaining,
  formatReset,
  formatRing,
  parseAntigravityStdout,
  parseCodexStdout,
} from "../extensions/ai-usage/src/format";

test("ai-usage shared quota helpers strictly floor remaining percentages and never round up to 100%", () => {
  // 99.98% used -> 0.02% remaining -> <0.1% / <1%
  expect(formatRemaining(100 - 99.98)).toBe("<0.1%");
  expect(formatRing(100 - 99.98)).toBe("<1%");

  // 0.4% used -> 99.6% remaining -> ring floors to 99%, never rounds up to 100%
  expect(formatRemaining(100 - 0.4)).toBe("99.6%");
  expect(formatRing(100 - 0.4)).toBe("99%");

  // 0.01% used -> 99.99% remaining -> floors to 99.9% and 99%
  expect(formatRemaining(100 - 0.01)).toBe("99.9%");
  expect(formatRing(100 - 0.01)).toBe("99%");

  // Exact boundaries and clamping
  expect(formatRemaining(100)).toBe("100%");
  expect(formatRing(100)).toBe("100%");
  expect(formatRemaining(0)).toBe("0%");
  expect(formatRing(0)).toBe("0%");
  expect(formatRemaining(-5)).toBe("0%");
  expect(formatRemaining(120)).toBe("100%");
  expect(formatRing(0.5)).toBe("<1%");
  expect(formatRemaining(20.01)).toBe("20%");

  // Reset formatting
  expect(formatReset(null)).toBe("Not started");
  expect(formatReset(Number.NaN)).toBe("Not started");
  expect(formatReset(0)).toBe("Not started");
  const nowSec = Math.floor(Date.now() / 1000);
  expect(formatReset(nowSec + 30)).toBe("Resets <1m");
  expect(formatReset(nowSec + 25 * 60 + 10)).toBe("Resets 25m");
  expect(formatReset(nowSec + 2 * 3600 + 15 * 60 + 10)).toBe("Resets 2h 15m");
  expect(formatReset(nowSec + 3 * 86400 + 4 * 3600 + 10)).toBe("Resets 3d 4h");
});

test("parseCodexStdout and parseAntigravityStdout parse valid provider JSON and ignore malformed lines", () => {
  const codexStdout = [
    "codex app-server starting...",
    JSON.stringify({ id: 0, result: { serverInfo: { name: "codex" } } }),
    JSON.stringify({
      id: 1,
      result: {
        rateLimitsByLimitId: {
          codex: {
            limitName: "Codex",
            primary: { usedPercent: 64, windowDurationMins: 300, resetsAt: 1893456000 },
            secondary: { usedPercent: 0, windowDurationMins: 10080, resetsAt: null },
          },
          "codex-mini": {
            limitName: "Mini",
            primary: { usedPercent: 12.5, windowDurationMins: 45, resetsAt: 1893459600000 },
          },
        },
      },
    }),
  ].join("\n");

  expect(parseCodexStdout(codexStdout)).toEqual([
    { name: "5h", remaining: 36, reset: 1893456000 },
    { name: "7d", remaining: 100, reset: null },
    { name: "Mini 45m", remaining: 87.5, reset: 1893459600 },
  ]);
  expect(parseCodexStdout("not json at all\n")).toEqual([]);

  const agyStdout = [
    "warning: checking account",
    JSON.stringify({
      status: "SUCCESS",
      command: {
        name: "usage",
        data: {
          groups: [
            {
              buckets: [
                { id: "gemini-5h", remaining_fraction: 1, reset_time: null },
                { id: "gemini-weekly", remaining_fraction: 0.996, reset_time: "2030-01-02T00:00:00Z" },
                { id: "other-bucket", remaining_fraction: 0.5, reset_time: 1893542400 },
              ],
            },
          ],
        },
      },
    }),
  ].join("\n");

  expect(parseAntigravityStdout(agyStdout)).toEqual([
    { name: "5h", remaining: 100, reset: null },
    { name: "7d", remaining: 99.6, reset: Math.floor(Date.parse("2030-01-02T00:00:00Z") / 1000) },
  ]);
  expect(parseAntigravityStdout(JSON.stringify({ status: "ERROR", command: { name: "usage" } }))).toEqual([]);
});

test("ai-usage/limits mounted as extension widget exposes dynamic ⌘K actions and mod+2 triggers Antigravity", async () => {
  const triggered: Array<{ widget: string; actionId: string }> = [];

  const app = await open("./WidgetsHarness.tsx", {
    platform: "macos",
    width: 748,
    height: 476,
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

  await app.keyboard.press("up");
  await app.keyboard.press("mod+k");
  await app.waitFor("Open Codex Usage");
  expect(app.texts()).toContain("Open Antigravity Usage");
  expect(app.texts()).toContain("Refresh AI Limits");

  await app.keyboard.press("escape");
  await app.keyboard.press("mod+2");
  await app.waitUntil(() => triggered.length === 1);
  expect(triggered).toEqual([{ widget: "ai-usage/limits", actionId: "antigravity" }]);
});
