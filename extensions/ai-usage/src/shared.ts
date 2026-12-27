import { bip } from "@bip/api";
import {
  CLAUDE_SECRET_KEY,
  clampRemaining,
  isStoredSnapshot,
  parseAntigravityStdout,
  parseCodexStdout,
  parseTimestamp,
  type LimitWindow,
  type ProviderReport,
  type StoredSnapshot,
} from "./format";

export * from "./format";

const HTTP_TIMEOUT_MS = 10_000;

async function fetchWithTimeout(
  url: string,
  init: RequestInit,
  timeoutMs = HTTP_TIMEOUT_MS,
): Promise<Response> {
  let controller: AbortController | undefined;
  if (typeof AbortController !== "undefined") {
    try {
      controller = new AbortController();
    } catch {
      controller = undefined;
    }
  }
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeoutPromise = new Promise<never>((_, reject) => {
    timer = setTimeout(() => {
      try {
        controller?.abort();
      } catch {
        // Ignore abort errors on runtimes with partial AbortController support.
      }
      reject(new Error(`Request timed out after ${timeoutMs}ms`));
    }, timeoutMs);
  });
  try {
    const reqInit: RequestInit = controller ? { ...init, signal: controller.signal } : init;
    const fetchPromise = fetch(url, reqInit);
    fetchPromise.catch(() => undefined);
    return await Promise.race([fetchPromise, timeoutPromise]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

const CODEX_HANDSHAKE =
  [
    JSON.stringify({
      id: 0,
      method: "initialize",
      params: { clientInfo: { name: "bip-ai-usage", version: "0.1.0" } },
    }),
    JSON.stringify({ method: "initialized", params: {} }),
    JSON.stringify({ id: 1, method: "account/rateLimits/read" }),
  ].join("\n") + "\n";

export async function fetchCodex(): Promise<ProviderReport> {
  try {
    const res = await bip.exec("codex", ["app-server"], {
      stdin: CODEX_HANDSHAKE,
      untilStdout: '"rateLimits',
      timeoutMs: 10_000,
    });
    const windows = parseCodexStdout(res.stdout);
    if (windows.length > 0) {
      return { id: "codex", name: "Codex", windows, status: "Connected", error: null, configured: true };
    }
    return {
      id: "codex",
      name: "Codex",
      windows: [],
      status: res.status === 0 ? "Check login" : "Unavailable",
      error: res.stderr.trim() || "No Codex rate limits returned",
      configured: true,
    };
  } catch (error) {
    return {
      id: "codex",
      name: "Codex",
      windows: [],
      status: "Unavailable",
      error: String(error),
      configured: true,
    };
  }
}

export async function fetchAntigravity(): Promise<ProviderReport> {
  try {
    const res = await bip.exec("agy", ["usage", "--json"], { timeoutMs: 10_000 });
    const windows = parseAntigravityStdout(res.stdout);
    if (windows.length > 0) {
      return {
        id: "antigravity",
        name: "Antigravity",
        windows,
        status: "Connected",
        error: null,
        configured: true,
      };
    }
    return {
      id: "antigravity",
      name: "Antigravity",
      windows: [],
      status: res.status === 0 ? "Check login" : "Unavailable",
      error: res.stderr.trim() || "No Antigravity limits returned",
      configured: true,
    };
  } catch (error) {
    return {
      id: "antigravity",
      name: "Antigravity",
      windows: [],
      status: "Unavailable",
      error: String(error),
      configured: true,
    };
  }
}

export async function fetchClaude(): Promise<ProviderReport> {
  try {
    const apiKey = await bip.secrets.get(CLAUDE_SECRET_KEY);
    if (!apiKey || !apiKey.trim()) {
      return {
        id: "claude",
        name: "Claude",
        windows: [],
        status: "Not configured",
        error: null,
        configured: false,
      };
    }
    const response = await fetchWithTimeout("https://api.anthropic.com/v1/models", {
      method: "GET",
      headers: {
        "x-api-key": apiKey.trim(),
        "anthropic-version": "2023-06-01",
      },
    });
    if (!response.ok) {
      return {
        id: "claude",
        name: "Claude",
        windows: [],
        status: response.status === 401 ? "Invalid key" : `HTTP ${response.status}`,
        error: `Anthropic API returned ${response.status}`,
        configured: true,
      };
    }
    const windows: LimitWindow[] = [];
    const readQuota = (label: string, remKey: string, limKey: string, resetKey: string) => {
      const remRaw = response.headers.get(remKey);
      const limRaw = response.headers.get(limKey);
      if (!remRaw || !limRaw || !remRaw.trim() || !limRaw.trim()) return;
      const rem = Number(remRaw);
      const lim = Number(limRaw);
      if (Number.isFinite(rem) && Number.isFinite(lim) && rem >= 0 && lim > 0) {
        windows.push({
          name: label,
          remaining: clampRemaining((rem / lim) * 100),
          reset: parseTimestamp(response.headers.get(resetKey)),
        });
      }
    };
    readQuota(
      "Requests",
      "anthropic-ratelimit-requests-remaining",
      "anthropic-ratelimit-requests-limit",
      "anthropic-ratelimit-requests-reset",
    );
    readQuota(
      "Tokens",
      "anthropic-ratelimit-tokens-remaining",
      "anthropic-ratelimit-tokens-limit",
      "anthropic-ratelimit-tokens-reset",
    );
    return {
      id: "claude",
      name: "Claude",
      windows,
      status: windows.length > 0 ? "Connected" : "Key verified (no quota headers)",
      error: null,
      configured: true,
    };
  } catch (error) {
    return {
      id: "claude",
      name: "Claude",
      windows: [],
      status: "Offline",
      error: String(error),
      configured: true,
    };
  }
}

export async function refreshSnapshot(previous?: ProviderReport[]): Promise<StoredSnapshot> {
  let priorList = previous;
  if (!priorList) {
    try {
      const cached = await bip.storage.get<StoredSnapshot>("snapshot");
      if (isStoredSnapshot(cached)) priorList = cached.providers;
    } catch {
      // Ignore storage read errors before live refresh.
    }
  }

  const [codex, antigravity, claude] = await Promise.all([
    fetchCodex(),
    fetchAntigravity(),
    fetchClaude(),
  ]);

  const merged = [codex, antigravity, claude].map(next => {
    if (next.windows.length > 0 || !next.error) return next;
    const prior = priorList?.find(p => p.id === next.id);
    if (prior && prior.windows.length > 0) {
      return { ...prior, status: "Stale", error: next.error };
    }
    return next;
  });

  const snap: StoredSnapshot = {
    updatedAt: Date.now(),
    providers: merged,
  };

  const shared = bip.state<StoredSnapshot | null>("snapshot", null);
  await Promise.all([
    bip.storage.set("snapshot", snap).catch(() => undefined),
    shared.set(snap).catch(() => undefined),
  ]);
  return snap;
}
