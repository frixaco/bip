import {
  bip,
  Button,
  Canvas,
  cleanup,
  computed,
  Input,
  mount,
  Scroll,
  signal,
  Text,
  token,
  ui,
  View,
} from "@bip/api";

type LimitWindow = {
  name: string;
  remaining: number;
  reset: number | null;
};

type ProviderReport = {
  id: "codex" | "antigravity" | "claude";
  name: string;
  windows: LimitWindow[];
  status: string;
  error: string | null;
  configured: boolean;
};

type StoredSnapshot = {
  updatedAt: number;
  providers: ProviderReport[];
};

const POLL_MS = 180_000;
const CLAUDE_SECRET_KEY = "claude_api_key";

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

function clampRemaining(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(100, value));
}

// Never round up remaining quota: 99.95% remaining shows 99.9%, never 100%.
function formatRemaining(pct: number): string {
  const left = clampRemaining(pct);
  if (left <= 0) return "0%";
  if (left < 0.1) return "<0.1%";
  if (left >= 100) return "100%";
  const tenths = Math.min(999, Math.floor(left * 10 + 1e-12));
  return `${tenths / 10}%`;
}

function formatRing(pct: number): string {
  const left = clampRemaining(pct);
  if (left <= 0) return "0%";
  if (left < 1) return "<1%";
  if (left >= 100) return "100%";
  return `${Math.min(99, Math.floor(left + 1e-12))}%`;
}

function formatReset(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds <= 0) {
    return "Not started";
  }
  const delta = Math.max(0, Math.floor(seconds - Date.now() / 1000));
  if (delta < 60) return "Resets <1m";
  if (delta < 3600) return `Resets ${Math.floor(delta / 60)}m`;
  if (delta < 86400) {
    const h = Math.floor(delta / 3600);
    const m = Math.floor((delta % 3600) / 60);
    return m > 0 ? `Resets ${h}h ${m}m` : `Resets ${h}h`;
  }
  const d = Math.floor(delta / 86400);
  const h = Math.floor((delta % 86400) / 3600);
  return h > 0 ? `Resets ${d}d ${h}h` : `Resets ${d}d`;
}

function parseTimestamp(raw: unknown): number | null {
  if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) {
    return raw > 1e12 ? Math.floor(raw / 1000) : Math.floor(raw);
  }
  if (typeof raw === "string" && raw.trim().length > 0) {
    const ms = Date.parse(raw);
    if (Number.isFinite(ms) && ms > 0) return Math.floor(ms / 1000);
  }
  return null;
}

function parseCodexStdout(stdout: string): LimitWindow[] {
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

function parseAntigravityStdout(stdout: string): LimitWindow[] {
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
        if (group && typeof group === "object" && Array.isArray((group as Record<string, unknown>).buckets)) {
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

async function fetchCodex(): Promise<ProviderReport> {
  try {
    const res = await bip.exec("codex", ["app-server"], {
      stdin: CODEX_HANDSHAKE,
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

async function fetchAntigravity(): Promise<ProviderReport> {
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

async function fetchClaude(): Promise<ProviderReport> {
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
    const response = await fetch("https://api.anthropic.com/v1/models", {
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

function RemainingRing(p: { percent: number; size?: number; strokeWidth?: number; label?: string; muted?: boolean }) {
  const size = () => p.size ?? 44;
  const strokeWidth = () => p.strokeWidth ?? 3.5;
  const pct = () => clampRemaining(p.percent);
  const low = () => !p.muted && pct() <= 20;

  return (
    <View
      accessibilityLabel={`${formatRemaining(pct())} remaining`}
      class="items-center justify-center"
      style={{ width: size(), height: size() }}
    >
      <Canvas
        style={{ width: size(), height: size() }}
        draw={(cx, { width, height }) => {
          const sw = strokeWidth();
          const r = Math.max(1, (Math.min(width, height) - sw) / 2);
          const centerX = width / 2;
          const centerY = height / 2;
          const current = pct();

          cx.save();
          cx.lineWidth = sw;
          cx.lineCap = "round";

          cx.beginPath();
          cx.strokeStyle = token("divider");
          cx.arc(centerX, centerY, r, 0, Math.PI * 2);
          cx.stroke();

          if (current > 0) {
            const start = -Math.PI / 2;
            const end = start + (current / 100) * Math.PI * 2;
            cx.beginPath();
            cx.strokeStyle = p.muted
              ? token("muted-foreground")
              : low()
                ? token("primary")
                : token("foreground");
            cx.arc(centerX, centerY, r, start, end);
            cx.stroke();
          }
          cx.restore();
        }}
      />
      <View class="absolute inset-0 items-center justify-center">
        <Text
          class={`text-[10px] font-medium tabular-nums ${
            p.muted ? "text-muted-foreground" : low() ? "text-primary" : "text-foreground"
          }`}
        >
          {p.label ?? formatRing(pct())}
        </Text>
      </View>
    </View>
  );
}

function AiUsageApp() {
  const updatedAt = bip.state<number>("updated_at", 0);
  const syncState = bip.state<string>("sync_state", "idle");
  const providers = signal<ProviderReport[]>([
    { id: "codex", name: "Codex", windows: [], status: "Checking…", error: null, configured: true },
    { id: "antigravity", name: "Antigravity", windows: [], status: "Checking…", error: null, configured: true },
    { id: "claude", name: "Claude", windows: [], status: "Not configured", error: null, configured: false },
  ]);
  const loading = signal(false);
  const showClaudeSetup = signal(false);
  const claudeDraft = signal("");
  const feedback = signal<string | null>(null);

  const claudeConfigured = computed(() => providers().some(p => p.id === "claude" && p.configured));

  let disposed = false;

  async function loadCached() {
    try {
      const cached = await bip.storage.get<StoredSnapshot>("snapshot");
      if (!disposed && cached && Array.isArray(cached.providers) && cached.providers.length > 0) {
        providers.set(cached.providers);
        if (typeof cached.updatedAt === "number") {
          await updatedAt.set(cached.updatedAt);
        }
      }
    } catch {
      // Ignore unreadable cache and proceed with live refresh.
    }
  }

  async function refresh() {
    if (disposed || loading()) return;
    loading.set(true);
    feedback.set(null);
    await syncState.set("refreshing");
    try {
      const [codex, antigravity, claude] = await Promise.all([
        fetchCodex(),
        fetchAntigravity(),
        fetchClaude(),
      ]);
      if (disposed) return;
      const previous = providers();
      const merged = [codex, antigravity, claude].map(next => {
        if (next.windows.length > 0 || !next.error) return next;
        const prior = previous.find(p => p.id === next.id);
        if (prior && prior.windows.length > 0) {
          return { ...prior, status: "Stale", error: next.error };
        }
        return next;
      });
      const now = Date.now();
      providers.set(merged);
      await updatedAt.set(now);
      await bip.storage.set("snapshot", { updatedAt: now, providers: merged });
      await syncState.set("ready");
    } catch (error) {
      if (!disposed) feedback.set(String(error));
      await syncState.set("error");
    } finally {
      if (!disposed) loading.set(false);
    }
  }

  async function saveClaudeKey() {
    const trimmed = claudeDraft().trim();
    if (!trimmed) {
      feedback.set("Enter an Anthropic API key before saving.");
      return;
    }
    try {
      await bip.secrets.set(CLAUDE_SECRET_KEY, trimmed);
      claudeDraft.set("");
      showClaudeSetup.set(false);
      feedback.set("Claude API key saved in Keychain.");
      await refresh();
    } catch (error) {
      feedback.set(String(error));
    }
  }

  async function removeClaudeKey() {
    try {
      await bip.secrets.remove(CLAUDE_SECRET_KEY);
      claudeDraft.set("");
      showClaudeSetup.set(false);
      feedback.set("Claude API key removed from Keychain.");
      await refresh();
    } catch (error) {
      feedback.set(String(error));
    }
  }

  void loadCached().then(() => refresh());
  const stopPress = bip.onPress(() => {
    void refresh();
  });
  const intervalId = setInterval(() => {
    void refresh();
  }, POLL_MS);
  cleanup(() => {
    disposed = true;
    clearInterval(intervalId);
    stopPress();
  });

  const lastChecked = computed(() => {
    const ts = updatedAt();
    if (!ts) return "Not checked yet";
    const d = new Date(ts);
    const pad = (n: number) => String(n).padStart(2, "0");
    return `Updated ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  });

  return (
    <View class={`${ui.surface} p-3 gap-2.5`}>
      <View class="flex-row items-center justify-between gap-2">
        <View class="gap-0.5">
          <Text class={`${ui.title} font-medium`}>AI Limits Remaining</Text>
          <Text class={`${ui.muted} tabular-nums`}>
            {loading() || syncState() === "refreshing" ? "Refreshing local quotas…" : lastChecked()}
          </Text>
        </View>
        <View class="flex-row items-center gap-1.5">
          <Button
            testID="ai-usage-claude-key"
            accessibilityLabel="Configure optional Claude API key"
            onPress={() => showClaudeSetup.set(!showClaudeSetup())}
            class={ui.button}
          >
            <Text class={ui.secondary}>{claudeConfigured() ? "Claude Key" : "+ Claude"}</Text>
          </Button>
          <Button
            testID="ai-usage-refresh"
            accessibilityLabel="Refresh AI limits"
            disabled={loading()}
            onPress={() => void refresh()}
            class={ui.button}
          >
            <Text class={ui.title}>{loading() ? "Refreshing…" : "Refresh"}</Text>
          </Button>
        </View>
      </View>

      <If when={showClaudeSetup()}>
        <View class={`${ui.card} p-2.5 gap-2`}>
          <Text class={ui.secondary}>
            Optional Claude API key (stored in macOS Keychain via bip.secrets, never written to config):
          </Text>
          <View class="flex-row items-center gap-2">
            <Input
              testID="ai-usage-claude-input"
              accessibilityLabel="Anthropic API key"
              placeholder="sk-ant-…"
              value={claudeDraft()}
              onChange={e => claudeDraft.set(e.value)}
              onSubmit={() => void saveClaudeKey()}
              class={`flex-1 ${ui.input}`}
            />
            <Button testID="ai-usage-claude-save" onPress={() => void saveClaudeKey()} class={ui.button}>
              <Text class={ui.title}>Save</Text>
            </Button>
            <If when={claudeConfigured()}>
              <Button testID="ai-usage-claude-remove" onPress={() => void removeClaudeKey()} class={ui.button}>
                <Text class={ui.error}>Remove</Text>
              </Button>
            </If>
          </View>
        </View>
      </If>

      <If when={feedback()}>
        {msg => <Text class={ui.muted}>{msg()}</Text>}
      </If>

      <Scroll class="flex-1" contentClass="gap-2">
        <Each of={providers()} key={provider => provider.id}>
          {provider => {
            const primary = computed(() => provider().windows[0] ?? null);
            const secondary = computed(() => provider().windows.slice(1));
            const stale = computed(() => provider().status === "Stale");
            return (
              <View testID={`ai-provider-${provider().id}`} class={`${ui.card} p-3 flex-row items-center gap-3`}>
                <If
                  when={primary()}
                  else={<RemainingRing percent={0} size={44} strokeWidth={3.5} label="—" muted />}
                >
                  {first => <RemainingRing percent={first().remaining} size={44} strokeWidth={3.5} />}
                </If>
                <View class="flex-1 min-w-0 gap-1">
                  <View class="flex-row items-center justify-between gap-2">
                    <Text class={`${ui.title} font-medium`}>{provider().name}</Text>
                    <Text class={stale() ? ui.error : ui.muted}>{provider().status}</Text>
                  </View>
                  <If
                    when={provider().windows.length > 0}
                    else={
                      <Text class={ui.muted}>
                        {provider().configured
                          ? provider().error ?? "No active quota windows"
                          : "Configure an API key in Keychain to read Claude rate limits"}
                      </Text>
                    }
                  >
                    <View class="flex-row flex-wrap items-center gap-2">
                      <Each of={provider().windows} key={w => `${provider().id}-${w.name}`}>
                        {win => {
                          const low = () => win().remaining <= 20;
                          return (
                            <View class={`${ui.pill} ${low() ? "bg-primary-soft border-primary-border" : ""}`}>
                              <Text class={`text-[11px] font-medium tabular-nums ${low() ? "text-primary" : "text-foreground"}`}>
                                {`${win().name} ${formatRemaining(win().remaining)}`}
                              </Text>
                              <Text class="text-[10px] text-muted-foreground tabular-nums">
                                {formatReset(win().reset)}
                              </Text>
                            </View>
                          );
                        }}
                      </Each>
                    </View>
                  </If>
                  <If when={secondary().length === 0 && primary()}>
                    {() => (
                      <Text class={`${ui.muted} tabular-nums`}>
                        {`${primary()!.name} window · ${formatReset(primary()!.reset)}`}
                      </Text>
                    )}
                  </If>
                </View>
              </View>
            );
          }}
        </Each>
      </Scroll>
    </View>
  );
}

mount(AiUsageApp);
