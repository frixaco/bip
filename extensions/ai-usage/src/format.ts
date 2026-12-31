export type ProviderId = "codex" | "antigravity" | "claude";

export type LimitWindow = {
  name: string;
  remaining: number;
  reset: number | null;
};

export type ProviderReport = {
  id: ProviderId;
  name: string;
  windows: LimitWindow[];
  status: string;
  error: string | null;
  configured: boolean;
};

export type StoredSnapshot = {
  updatedAt: number;
  providers: ProviderReport[];
};

export const CLAUDE_SECRET_KEY = "claude_api_key";
export const STALE_AFTER_MS = 60_000;
export const DEFAULT_LOW_THRESHOLD = 20;

export const PROVIDER_URLS: Record<ProviderId, string> = {
  codex: "https://chatgpt.com/codex/settings/usage",
  antigravity: "https://antigravity.google.com/",
  claude: "https://console.anthropic.com/settings/limits",
};

export const SHORT_DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const;

export const DEFAULT_PROVIDERS: ProviderReport[] = [
  { id: "codex", name: "Codex", windows: [], status: "Checking…", error: null, configured: true },
  { id: "antigravity", name: "Antigravity", windows: [], status: "Checking…", error: null, configured: true },
  { id: "claude", name: "Claude", windows: [], status: "Not configured", error: null, configured: false },
];

export function clampRemaining(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(100, value));
}

// Never round up remaining quota: 99.95% remaining shows 99.9%, never 100%.
export function formatRemaining(pct: number): string {
  const left = clampRemaining(pct);
  if (left <= 0) return "0%";
  if (left < 0.1) return "<0.1%";
  if (left >= 100) return "100%";
  const tenths = Math.min(999, Math.floor(left * 10 + 1e-12));
  return `${tenths / 10}%`;
}

// Never round up remaining quota on rings: 99.9% shows 99%, <1% shows <1%.
export function formatRing(pct: number): string {
  const left = clampRemaining(pct);
  if (left <= 0) return "0%";
  if (left < 1) return "<1%";
  if (left >= 100) return "100%";
  return `${Math.min(99, Math.floor(left + 1e-12))}%`;
}

export function formatReset(seconds: number | null, nowMs = Date.now()): string {
  const countdown = formatCountdown(seconds, nowMs);
  return countdown ? `Resets ${countdown}` : "Not started";
}

export function formatCountdown(seconds: number | null, nowMs = Date.now()): string | null {
  if (seconds === null || !Number.isFinite(seconds) || seconds <= 0) return null;
  const delta = Math.max(0, Math.floor(seconds - nowMs / 1000));
  if (delta < 60) return "<1m";
  if (delta < 3600) return `${Math.floor(delta / 60)}m`;
  if (delta < 86400) {
    const h = Math.floor(delta / 3600);
    const m = Math.floor((delta % 3600) / 60);
    return m > 0 ? `${h}h ${m}m` : `${h}h`;
  }
  const d = Math.floor(delta / 86400);
  const h = Math.floor((delta % 86400) / 3600);
  return h > 0 ? `${d}d ${h}h` : `${d}d`;
}

export function windowLabel(name: string): string {
  return name === "7d" ? "weekly" : name.toLowerCase();
}

export function parseThreshold(raw: unknown): number {
  const parsed = typeof raw === "number" ? raw : typeof raw === "string" ? Number(raw) : NaN;
  if (!Number.isFinite(parsed)) return DEFAULT_LOW_THRESHOLD;
  return Math.max(1, Math.min(99, Math.floor(parsed)));
}

export function isStoredSnapshot(value: unknown): value is StoredSnapshot {
  if (!value || typeof value !== "object") return false;
  const obj = value as Record<string, unknown>;
  return typeof obj.updatedAt === "number" && Array.isArray(obj.providers);
}

export function parseTimestamp(raw: unknown): number | null {
  if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) {
    return raw > 1e12 ? Math.floor(raw / 1000) : Math.floor(raw);
  }
  if (typeof raw === "string" && raw.trim().length > 0) {
    const ms = Date.parse(raw);
    if (Number.isFinite(ms) && ms > 0) return Math.floor(ms / 1000);
  }
  return null;
}

export function parseCodexStdout(stdout: string): LimitWindow[] {
  let result: Record<string, unknown> | null = null;
  for (const line of stdout.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed.startsWith("{")) continue;
    try {
      const msg = JSON.parse(trimmed) as Record<string, unknown>;
      if (msg.id === 1 && msg.method === undefined && msg.result && typeof msg.result === "object") {
        result = msg.result as Record<string, unknown>;
        break;
      }
    } catch {
      // Ignore non-JSON preamble or diagnostic lines.
    }
  }
  if (!result) return [];

  const windows: LimitWindow[] = [];
  const collectBucket = (id: string, limits: unknown) => {
    if (!limits || typeof limits !== "object") return;
    const obj = limits as Record<string, unknown>;
    const limitName = typeof obj.limitName === "string" && obj.limitName ? obj.limitName : id;
    for (const key of ["primary", "secondary"] as const) {
      const entry = obj[key];
      if (!entry || typeof entry !== "object") continue;
      const w = entry as Record<string, unknown>;
      const used = typeof w.usedPercent === "number" ? w.usedPercent : NaN;
      if (!Number.isFinite(used) || used < 0 || used > 100) continue;
      const mins = typeof w.windowDurationMins === "number" ? w.windowDurationMins : 0;
      const span =
        mins === 10080
          ? "7d"
          : mins > 0 && mins % 60 === 0
            ? `${mins / 60}h`
            : mins > 0
              ? `${mins}m`
              : key;
      const name = id === "codex" ? span : `${limitName} ${span}`;
      const reset = parseTimestamp(w.resetsAt);
      if (reset !== null || used === 0) {
        windows.push({ name, remaining: clampRemaining(100 - used), reset });
      }
    }
  };

  const byId = result.rateLimitsByLimitId;
  if (byId && typeof byId === "object" && Object.keys(byId as Record<string, unknown>).length > 0) {
    for (const [id, limits] of Object.entries(byId as Record<string, unknown>)) {
      collectBucket(id, limits);
    }
  } else {
    collectBucket("codex", result.rateLimits);
  }
  return windows;
}

export function parseAntigravityStdout(stdout: string): LimitWindow[] {
  for (const line of stdout.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed.startsWith("{")) continue;
    try {
      const reply = JSON.parse(trimmed) as Record<string, unknown>;
      const command = reply.command as Record<string, unknown> | undefined;
      if (reply.status !== "SUCCESS" || command?.name !== "usage") continue;
      const data = command.data as Record<string, unknown> | undefined;
      const groups = Array.isArray(data?.groups) ? data.groups : [];
      const buckets: Record<string, unknown>[] = [];
      for (const group of groups) {
        if (
          group &&
          typeof group === "object" &&
          Array.isArray((group as Record<string, unknown>).buckets)
        ) {
          for (const bucket of (group as Record<string, unknown>).buckets as unknown[]) {
            if (bucket && typeof bucket === "object") {
              buckets.push(bucket as Record<string, unknown>);
            }
          }
        }
      }
      const windows: LimitWindow[] = [];
      for (const [id, name] of [
        ["gemini-5h", "5h"],
        ["gemini-weekly", "7d"],
      ] as const) {
        const bucket = buckets.find(b => b.id === id);
        if (!bucket) continue;
        const left = typeof bucket.remaining_fraction === "number" ? bucket.remaining_fraction : NaN;
        if (!Number.isFinite(left) || left < 0 || left > 1) continue;
        const reset = parseTimestamp(bucket.reset_time);
        if (left === 1 && bucket.reset_time == null) {
          windows.push({ name, remaining: 100, reset: null });
        } else if (reset !== null) {
          windows.push({ name, remaining: clampRemaining(left * 100), reset });
        }
      }
      return windows;
    } catch {
      // Try next line.
    }
  }
  return [];
}
