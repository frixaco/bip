// Deterministic test clock anchors.
// All tests start at a fixed wall-clock instant instead of reading system time.

export const CLOCK_SWEEP_INSTANTS = [
  { name: "mid-year", ms: Date.UTC(2026, 5, 15, 12, 0, 0) },
  { name: "year-end", ms: Date.UTC(2026, 11, 31, 23, 59, 30) },
  { name: "leap-day", ms: Date.UTC(2028, 1, 29, 12, 0, 0) },
  { name: "dst-spring-forward", ms: Date.UTC(2026, 2, 8, 9, 59, 30) },
  { name: "dst-fall-back", ms: Date.UTC(2026, 10, 1, 5, 30, 0) },
] as const;

function readEnvClockMs(): number {
  const env = (globalThis as { process?: { env?: Record<string, string | undefined> } }).process?.env;
  const raw = env?.BIP_TEST_CLOCK_MS;
  if (raw) {
    const parsed = Number(raw);
    if (Number.isFinite(parsed)) return parsed;
  }
  return CLOCK_SWEEP_INSTANTS[0].ms;
}

export const FIXED_TIME: number = readEnvClockMs();
export const FIXED_NOW_SEC: number = Math.floor(FIXED_TIME / 1000);
