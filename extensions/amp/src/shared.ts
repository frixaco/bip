import { bip } from "@bip/api";

export type ThreadPhase = "awaiting_approval" | "working" | "idle";

export type AmpThread = {
  id: string;
  title: string;
  phase: ThreadPhase;
  progress: number | null;
  updatedAt: string | null;
  source: "local" | "api";
};

export type StoredThreads = {
  updatedAt: number;
  threads: AmpThread[];
  hasToken: boolean;
  error: string | null;
};

type TrackedIslandEntry = {
  phase: ThreadPhase;
  title: string;
};

type TrackedIslandMap = Record<string, TrackedIslandEntry>;

export const API_TOKEN_KEY = "api_token";
export const THREAD_URL_PREFIX = "https://ampcode.com/threads/";
export const REX_BUNDLE_ID = "com.superlogical.rex";
export const STALE_AFTER_MS = 15_000;

export function threadUrl(id: string): string {
  return `${THREAD_URL_PREFIX}${id}`;
}

export function phaseLabel(phase: ThreadPhase): string {
  switch (phase) {
    case "awaiting_approval":
      return "Needs approval";
    case "working":
      return "Working";
    default:
      return "Idle";
  }
}

export function isStoredThreads(value: unknown): value is StoredThreads {
  if (!value || typeof value !== "object") return false;
  const obj = value as Record<string, unknown>;
  return typeof obj.updatedAt === "number" && Array.isArray(obj.threads);
}

function extractThreadId(row: Record<string, unknown>): string | null {
  let raw: string | null = null;
  if (typeof row.id === "string") {
    raw = row.id;
  } else if (typeof row.url === "string" && row.url.startsWith(THREAD_URL_PREFIX)) {
    raw = row.url.slice(THREAD_URL_PREFIX.length);
  }
  if (!raw || !raw.startsWith("T-")) return null;
  const suffix = raw.slice(2);
  if (suffix.length === 0 || suffix.length > 128 || !/^[A-Za-z0-9-]+$/.test(suffix)) {
    return null;
  }
  return raw;
}

function activityIdFor(threadId: string): string {
  const slug = threadId.toLowerCase().replace(/[^a-z0-9_-]/g, "");
  return `amp_${slug}`.slice(0, 64);
}

function parsePhase(row: Record<string, unknown>): ThreadPhase {
  const agentState =
    row.agentState && typeof row.agentState === "object"
      ? (row.agentState as Record<string, unknown>).state
      : undefined;
  const rawState =
    typeof agentState === "string" ? agentState : typeof row.status === "string" ? row.status : "";
  if (rawState === "awaiting_approval" || rawState === "awaiting-approval") {
    return "awaiting_approval";
  }
  if (row.working === true || rawState === "working") {
    return "working";
  }
  return "idle";
}

function parseProgress(row: Record<string, unknown>): number | null {
  const val = row.progress;
  if (typeof val === "number" && Number.isFinite(val) && val >= 0 && val <= 1) {
    return val;
  }
  return null;
}

function parseThreadRows(payload: unknown, source: "local" | "api"): AmpThread[] {
  const list = Array.isArray(payload)
    ? payload
    : payload && typeof payload === "object" && Array.isArray((payload as Record<string, unknown>).threads)
      ? ((payload as Record<string, unknown>).threads as unknown[])
      : [];

  const seen = new Set<string>();
  const threads: AmpThread[] = [];
  for (const item of list) {
    if (!item || typeof item !== "object") continue;
    const row = item as Record<string, unknown>;
    const id = extractThreadId(row);
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const rawTitle =
      typeof row.title === "string" ? row.title.replace(/[\x00-\x1f\x7f]+/g, " ").trim() : "";
    const updated =
      typeof row.updatedAt === "string"
        ? row.updatedAt
        : typeof row.updated_at === "string"
          ? row.updated_at
          : null;
    threads.push({
      id,
      title: (rawTitle || id).slice(0, 200),
      phase: parsePhase(row),
      progress: parseProgress(row),
      updatedAt: updated,
      source,
    });
    if (threads.length >= 64) break;
  }
  return threads;
}

function parseCliOutput(stdout: string): AmpThread[] {
  const trimmed = stdout.trim();
  if (!trimmed) return [];
  try {
    return parseThreadRows(JSON.parse(trimmed), "local");
  } catch {
    // Fallback for JSONL snapshot output: keep the latest valid JSON line.
    const lines = trimmed.split("\n");
    for (let i = lines.length - 1; i >= 0; i--) {
      const line = lines[i].trim();
      if (!line) continue;
      try {
        const parsed = parseThreadRows(JSON.parse(line), "local");
        if (parsed.length > 0) return parsed;
      } catch {
        // Ignore partial or log lines.
      }
    }
    return [];
  }
}

export async function fetchLocalThreads(): Promise<{ threads: AmpThread[]; error: string | null }> {
  try {
    const res = await bip.exec("amp", ["threads", "list", "--json"], { timeoutMs: 8_000 });
    if (res.status !== 0 && !res.stdout.trim()) {
      return { threads: [], error: res.stderr.trim() || `amp exited with status ${res.status}` };
    }
    return { threads: parseCliOutput(res.stdout), error: null };
  } catch (error) {
    return { threads: [], error: String(error) };
  }
}

export async function fetchApprovalThreadsFromApi(
  apiToken: string,
): Promise<{ threads: AmpThread[]; error: string | null }> {
  try {
    const response = await fetch("https://ampcode.com/api/internal/threads?status=awaiting_approval", {
      method: "GET",
      headers: {
        Authorization: `Bearer ${apiToken}`,
        Accept: "application/json",
      },
    });
    if (!response.ok) {
      return {
        threads: [],
        error: response.status === 401 ? "Amp API token rejected (401)" : `Amp API HTTP ${response.status}`,
      };
    }
    const body = await response.json();
    const parsed = parseThreadRows(body, "api").map(thread => ({
      ...thread,
      phase: thread.phase === "idle" ? ("awaiting_approval" as const) : thread.phase,
    }));
    return { threads: parsed, error: null };
  } catch (error) {
    return { threads: [], error: String(error) };
  }
}

export function mergeThreads(local: AmpThread[], api: AmpThread[]): AmpThread[] {
  const byId = new Map<string, AmpThread>();
  for (const thread of local) {
    byId.set(thread.id, thread);
  }
  for (const remote of api) {
    const existing = byId.get(remote.id);
    if (!existing || remote.phase === "awaiting_approval") {
      byId.set(remote.id, {
        ...existing,
        ...remote,
        title: remote.title !== remote.id ? remote.title : existing?.title ?? remote.title,
      });
    }
  }
  const rank = (phase: ThreadPhase) =>
    phase === "awaiting_approval" ? 0 : phase === "working" ? 1 : 2;
  return Array.from(byId.values()).sort(
    (a, b) => rank(a.phase) - rank(b.phase) || a.id.localeCompare(b.id),
  );
}

async function syncIslandActivities(threads: AmpThread[], sounds: boolean): Promise<void> {
  let prevTracked: TrackedIslandMap = {};
  try {
    const stored = await bip.storage.get<TrackedIslandMap>("island_tracked");
    if (stored && typeof stored === "object" && !Array.isArray(stored)) {
      prevTracked = stored;
    }
  } catch {
    // Ignore unreadable tracking map and rebuild from current threads.
  }

  const currentById = new Map<string, AmpThread>();
  for (const thread of threads) {
    currentById.set(thread.id, thread);
  }

  const nextTracked: TrackedIslandMap = {};

  for (const thread of threads) {
    const actId = activityIdFor(thread.id);
    const prev = prevTracked[thread.id];
    if (thread.phase === "awaiting_approval") {
      const newlyWaiting = prev?.phase !== "awaiting_approval";
      try {
        await bip.island.push({
          id: actId,
          title: `Approval needed: ${thread.title}`,
          when: REX_BUNDLE_ID,
          ...(sounds && newlyWaiting ? { sound: "attention" as const } : {}),
        });
        nextTracked[thread.id] = { phase: thread.phase, title: thread.title };
      } catch {
        // Skip rejected activity update without blocking remaining threads.
      }
    } else if (thread.phase === "working") {
      try {
        await bip.island.push({
          id: actId,
          title: thread.title,
          ...(thread.progress !== null ? { progress: thread.progress } : {}),
          when: REX_BUNDLE_ID,
        });
        nextTracked[thread.id] = { phase: thread.phase, title: thread.title };
      } catch {
        // Skip rejected activity update without blocking remaining threads.
      }
    } else if (prev) {
      try {
        await bip.island.end(actId, `Finished: ${thread.title}`, sounds ? "done" : undefined);
      } catch {
        // Activity may already have expired.
      }
    }
  }

  for (const [id, prev] of Object.entries(prevTracked)) {
    if (!currentById.has(id)) {
      const actId = activityIdFor(id);
      const finished = prev.phase === "working";
      try {
        await bip.island.end(
          actId,
          finished ? `Finished: ${prev.title}` : undefined,
          sounds && finished ? "done" : undefined,
        );
      } catch {
        // Activity already cleared.
      }
    }
  }

  await bip.storage.set("island_tracked", nextTracked).catch(() => undefined);
}

export async function pollThreads(): Promise<StoredThreads> {
  const [soundsSetting, tokenResult] = await Promise.all([
    bip.settings.get<boolean>("sounds", true).catch(() => true),
    bip.secrets
      .get(API_TOKEN_KEY)
      .then(value => ({ value, error: null as string | null }))
      .catch(error => ({ value: undefined as string | undefined, error: String(error) })),
  ]);

  const sounds = soundsSetting !== false;
  const trimmedToken = tokenResult.value?.trim() ?? "";
  const tokenPresent = trimmedToken.length > 0;

  const [localResult, apiResult] = await Promise.all([
    fetchLocalThreads(),
    tokenPresent
      ? fetchApprovalThreadsFromApi(trimmedToken)
      : Promise.resolve({ threads: [] as AmpThread[], error: tokenResult.error }),
  ]);

  const merged = mergeThreads(localResult.threads, apiResult.threads);
  await syncIslandActivities(merged, sounds);

  const errors = [localResult.error, apiResult.error].filter((e): e is string => Boolean(e));
  const snap: StoredThreads = {
    updatedAt: Date.now(),
    threads: merged,
    hasToken: tokenPresent,
    error: errors.length > 0 ? errors.join(" · ") : null,
  };

  const shared = bip.state<StoredThreads | null>("threads", null);
  await Promise.all([
    bip.storage.set("threads", snap).catch(() => undefined),
    shared.set(snap).catch(() => undefined),
  ]);
  return snap;
}
