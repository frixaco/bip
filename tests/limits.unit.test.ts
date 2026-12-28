import { describe, expect, test } from "nsh/test";
import {
  formatRemaining,
  formatReset,
  formatRing,
  isStoredSnapshot,
  parseAntigravityStdout,
  parseCodexStdout,
  parseThreshold,
  parseTimestamp,
} from "../extensions/ai-usage/src/format";
import { CLOCK_SWEEP_INSTANTS, FIXED_TIME } from "./harness/clock";

describe("ai-usage quota formatting and parsers", () => {
  test("remaining percentage helpers strictly floor and never round up to 100%", () => {
    expect(formatRemaining(100 - 99.98)).toBe("<0.1%");
    expect(formatRing(100 - 99.98)).toBe("<1%");

    expect(formatRemaining(100 - 0.4)).toBe("99.6%");
    expect(formatRing(100 - 0.4)).toBe("99%");

    expect(formatRemaining(100 - 0.01)).toBe("99.9%");
    expect(formatRing(100 - 0.01)).toBe("99%");

    expect(formatRemaining(100)).toBe("100%");
    expect(formatRing(100)).toBe("100%");
    expect(formatRemaining(0)).toBe("0%");
    expect(formatRing(0)).toBe("0%");
    expect(formatRemaining(-5)).toBe("0%");
    expect(formatRemaining(120)).toBe("100%");
    expect(formatRing(0.5)).toBe("<1%");
    expect(formatRemaining(20.01)).toBe("20%");
  });

  test("formatReset is invariant across year-end, leap day, and DST instants", () => {
    for (const instant of CLOCK_SWEEP_INSTANTS) {
      const nowSec = Math.floor(instant.ms / 1000);
      expect(formatReset(null, instant.ms)).toBe("Not started");
      expect(formatReset(Number.NaN, instant.ms)).toBe("Not started");
      expect(formatReset(0, instant.ms)).toBe("Not started");
      expect(formatReset(nowSec + 30, instant.ms)).toBe("Resets <1m");
      expect(formatReset(nowSec + 25 * 60, instant.ms)).toBe("Resets 25m");
      expect(formatReset(nowSec + 2 * 3600 + 15 * 60, instant.ms)).toBe("Resets 2h 15m");
      expect(formatReset(nowSec + 3 * 86400 + 4 * 3600, instant.ms)).toBe("Resets 3d 4h");
    }
    expect(parseThreshold("15")).toBe(15);
    expect(parseThreshold("bad")).toBe(20);
    expect(parseTimestamp(FIXED_TIME)).toBe(Math.floor(FIXED_TIME / 1000));
    expect(isStoredSnapshot({ updatedAt: FIXED_TIME, providers: [] })).toBe(true);
    expect(isStoredSnapshot(null)).toBe(false);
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
});
