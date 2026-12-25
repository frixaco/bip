import {
  bip,
  Button,
  cleanup,
  computed,
  Input,
  mount,
  Scroll,
  signal,
  Text,
  ui,
  View,
} from "@bip/api";

type ThreadPhase = "awaiting_approval" | "working" | "idle";

type AmpThread = {
  id: string;
  title: string;
  phase: ThreadPhase;
  progress?: number;
  updatedAt: string | null;
  source: "local" | "api";
};

type StoredThreads = {
  updatedAt: number;
  threads: AmpThread[];
};

const POLL_MS = 15_000;
const API_TOKEN_KEY = "api_token";
const THREAD_URL_PREFIX = "https://ampcode.com/threads/";
const REX_BUNDLE_ID = "com.superlogical.rex";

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
  const rawState = typeof agentState === "string" ? agentState : typeof row.status === "string" ? row.status : "";
  if (rawState === "awaiting_approval" || rawState === "awaiting-approval") {
    return "awaiting_approval";
  }
  if (row.working === true || rawState === "working") {
    return "working";
  }
  return "idle";
}

function parseProgress(row: Record<string, unknown>): number | undefined {
  const val = row.progress;
  if (typeof val === "number" && Number.isFinite(val) && val >= 0 && val <= 1) {
    return val;
  }
  return undefined;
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
    const rawTitle = typeof row.title === "string" ? row.title.replace(/[\x00-\x1f\x7f]+/g, " ").trim() : "";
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

async function fetchLocalThreads(): Promise<{ threads: AmpThread[]; error: string | null }> {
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

async function fetchApprovalThreadsFromApi(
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

function mergeThreads(local: AmpThread[], api: AmpThread[]): AmpThread[] {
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
  return Array.from(byId.values()).sort((a, b) => rank(a.phase) - rank(b.phase) || a.id.localeCompare(b.id));
}

function phaseLabel(phase: ThreadPhase): string {
  switch (phase) {
    case "awaiting_approval":
      return "Awaiting approval";
    case "working":
      return "Working";
    default:
      return "Idle";
  }
}

function AmpExtensionApp() {
  const workingCount = bip.state<number>("working_count", 0);
  const waitingCount = bip.state<number>("waiting_count", 0);
  const threads = signal<AmpThread[]>([]);
  const selectedId = signal<string | null>(null);
  const loading = signal(false);
  const hasToken = signal(false);
  const showTokenForm = signal(false);
  const tokenDraft = signal("");
  const statusNote = signal<string | null>(null);
  const errorNote = signal<string | null>(null);

  const activeIsland = new Map<string, { phase: ThreadPhase; title: string }>();

  const selectedThread = computed(() => {
    const id = selectedId();
    const all = threads();
    return (id ? all.find(t => t.id === id) : undefined) ?? all[0] ?? null;
  });

  let disposed = false;

  async function syncIsland(nextThreads: AmpThread[]) {
    const currentById = new Map<string, AmpThread>();
    for (const thread of nextThreads) {
      currentById.set(thread.id, thread);
    }

    for (const thread of nextThreads) {
      const actId = activityIdFor(thread.id);
      if (thread.phase === "awaiting_approval") {
        try {
          await bip.island.push({
            id: actId,
            title: `Approval needed: ${thread.title}`,
            when: REX_BUNDLE_ID,
          });
          activeIsland.set(thread.id, { phase: thread.phase, title: thread.title });
        } catch {
          // Skip invalid or rejected activity update without blocking remaining threads.
        }
      } else if (thread.phase === "working") {
        try {
          await bip.island.push({
            id: actId,
            title: thread.title,
            progress: thread.progress,
            when: REX_BUNDLE_ID,
          });
          activeIsland.set(thread.id, { phase: thread.phase, title: thread.title });
        } catch {
          // Skip invalid or rejected activity update without blocking remaining threads.
        }
      } else if (activeIsland.has(thread.id)) {
        try {
          await bip.island.end(actId, `Finished: ${thread.title}`);
        } catch {
          // Activity may already have expired.
        }
        activeIsland.delete(thread.id);
      }
    }

    for (const [id, prev] of Array.from(activeIsland.entries())) {
      if (!currentById.has(id)) {
        const actId = activityIdFor(id);
        try {
          await bip.island.end(actId, prev.phase === "working" ? `Finished: ${prev.title}` : undefined);
        } catch {
          // Activity already cleared.
        }
        activeIsland.delete(id);
      }
    }
  }

  async function hydrate() {
    try {
      const [cached, storedToken] = await Promise.all([
        bip.storage.get<StoredThreads>("threads").catch(() => undefined),
        bip.secrets.get(API_TOKEN_KEY).catch(() => undefined),
      ]);
      if (disposed) return;
      hasToken.set(Boolean(storedToken && storedToken.trim().length > 0));
      if (cached && Array.isArray(cached.threads)) {
        threads.set(cached.threads);
      }
    } catch {
      // Ignore hydration errors and proceed with live poll.
    }
  }

  async function poll() {
    if (disposed || loading()) return;
    loading.set(true);
    errorNote.set(null);
    try {
      let storedToken: string | undefined;
      let secretError: string | null = null;
      try {
        storedToken = await bip.secrets.get(API_TOKEN_KEY);
      } catch (error) {
        secretError = String(error);
      }
      if (disposed) return;
      const tokenPresent = Boolean(storedToken && storedToken.trim().length > 0);
      hasToken.set(tokenPresent);

      const [localResult, apiResult] = await Promise.all([
        fetchLocalThreads(),
        tokenPresent
          ? fetchApprovalThreadsFromApi(storedToken!.trim())
          : Promise.resolve({ threads: [], error: secretError }),
      ]);
      if (disposed) return;

      const merged = mergeThreads(localResult.threads, apiResult.threads);
      threads.set(merged);

      const working = merged.filter(t => t.phase === "working").length;
      const waiting = merged.filter(t => t.phase === "awaiting_approval").length;
      await workingCount.set(working);
      await waitingCount.set(waiting);
      await bip.storage.set("threads", { updatedAt: Date.now(), threads: merged });
      await syncIsland(merged);

      const errors = [localResult.error, apiResult.error].filter(Boolean);
      errorNote.set(errors.length > 0 ? errors.join(" · ") : null);
      statusNote.set(
        tokenPresent
          ? "Local CLI + API approval check active"
          : "Local CLI only · Add API token for awaiting_approval checks",
      );
    } catch (error) {
      if (!disposed) errorNote.set(String(error));
    } finally {
      if (!disposed) loading.set(false);
    }
  }

  async function saveToken() {
    const trimmed = tokenDraft().trim();
    if (!trimmed) {
      errorNote.set("Enter an Amp API token before saving.");
      return;
    }
    try {
      await bip.secrets.set(API_TOKEN_KEY, trimmed);
      tokenDraft.set("");
      hasToken.set(true);
      showTokenForm.set(false);
      statusNote.set("Amp API token saved in Keychain.");
      await poll();
    } catch (error) {
      errorNote.set(String(error));
    }
  }

  async function clearToken() {
    try {
      await bip.secrets.remove(API_TOKEN_KEY);
      tokenDraft.set("");
      hasToken.set(false);
      showTokenForm.set(false);
      statusNote.set("Amp API token removed from Keychain.");
      await poll();
    } catch (error) {
      errorNote.set(String(error));
    }
  }

  void hydrate().then(() => poll());
  const stopPress = bip.onPress(() => {
    void poll();
  });
  const timer = setInterval(() => {
    void poll();
  }, POLL_MS);
  cleanup(() => {
    disposed = true;
    clearInterval(timer);
    stopPress();
  });

  return (
    <View class={`${ui.surface} p-3 gap-2.5`}>
      <View class="flex-row items-center justify-between gap-2">
        <View class="gap-0.5">
          <Text class={`${ui.title} font-medium`}>Amp Threads</Text>
          <Text class={`${ui.muted} tabular-nums`}>
            {`${waitingCount()} awaiting approval · ${workingCount()} working · ${threads().length} total`}
          </Text>
        </View>
        <View class="flex-row items-center gap-1.5">
          <Button
            testID="amp-token-toggle"
            accessibilityLabel="Configure Amp API token"
            onPress={() => showTokenForm.set(!showTokenForm())}
            class={ui.button}
          >
            <Text class={ui.secondary}>{hasToken() ? "API Token" : "+ API Token"}</Text>
          </Button>
          <Button
            testID="amp-refresh"
            accessibilityLabel="Refresh Amp threads"
            disabled={loading()}
            onPress={() => void poll()}
            class={ui.button}
          >
            <Text class={ui.title}>{loading() ? "Syncing…" : "Refresh"}</Text>
          </Button>
        </View>
      </View>

      <If when={showTokenForm()}>
        <View class={`${ui.card} p-2.5 gap-2`}>
          <Text class={ui.secondary}>
            Amp API token for awaiting_approval checks (stored in macOS Keychain via bip.secrets, never hardcoded):
          </Text>
          <View class="flex-row items-center gap-2">
            <Input
              testID="amp-token-input"
              accessibilityLabel="Amp API token"
              placeholder="amp_…"
              value={tokenDraft()}
              onChange={e => tokenDraft.set(e.value)}
              onSubmit={() => void saveToken()}
              class={`flex-1 ${ui.input}`}
            />
            <Button testID="amp-token-save" onPress={() => void saveToken()} class={ui.button}>
              <Text class={ui.title}>Save</Text>
            </Button>
            <If when={hasToken()}>
              <Button testID="amp-token-clear" onPress={() => void clearToken()} class={ui.button}>
                <Text class={ui.error}>Remove</Text>
              </Button>
            </If>
          </View>
        </View>
      </If>

      <If when={statusNote()}>
        {note => <Text class={ui.muted}>{note()}</Text>}
      </If>
      <If when={errorNote()}>
        {err => <Text class={ui.error}>{err()}</Text>}
      </If>

      <View class="flex-1 flex-row gap-2.5 min-h-0">
        <Scroll class="flex-1" contentClass="gap-1">
          <If
            when={threads().length > 0}
            else={
              <View class={`${ui.card} p-4 items-center justify-center gap-1`}>
                <Text class={ui.secondary}>No active Amp threads</Text>
                <Text class={ui.muted}>
                  Threads from amp CLI and API approval checks appear here and sync to Dynamic Island.
                </Text>
              </View>
            }
          >
            <Each of={threads()} key={t => t.id}>
              {thread => {
                const isSelected = () => selectedThread()?.id === thread().id;
                const needsApproval = () => thread().phase === "awaiting_approval";
                const isWorking = () => thread().phase === "working";
                return (
                  <Button
                    testID={`amp-thread-${thread().id}`}
                    accessibilityLabel={`${thread().title}, ${phaseLabel(thread().phase)}`}
                    onPress={() => selectedId.set(thread().id)}
                    class={`${ui.row} justify-between ${isSelected() ? "bg-accent" : "hover:bg-secondary"}`}
                  >
                    <View class="flex-1 min-w-0 gap-0.5">
                      <Text class={`${ui.title} line-clamp-1`}>{thread().title}</Text>
                      <Text class={`${ui.muted} tabular-nums line-clamp-1`}>{thread().id}</Text>
                    </View>
                    <View
                      class={`${ui.pill} ${
                        needsApproval() ? "bg-primary-soft border-primary-border" : ""
                      }`}
                    >
                      <Text
                        class={`text-[11px] font-medium ${
                          needsApproval()
                            ? "text-primary"
                            : isWorking()
                              ? "text-foreground"
                              : "text-muted-foreground"
                        }`}
                      >
                        {phaseLabel(thread().phase)}
                      </Text>
                    </View>
                  </Button>
                );
              }}
            </Each>
          </If>
        </Scroll>

        <If when={selectedThread()}>
          {thread => (
            <View testID="amp-inspector" class={`w-[220px] ${ui.card} p-3 gap-2`}>
              <Text class={`${ui.title} font-medium line-clamp-2`}>{thread().title}</Text>
              <View class={ui.divider} />
              <View class="gap-1">
                <Text class={ui.muted}>State</Text>
                <Text
                  class={
                    thread().phase === "awaiting_approval"
                      ? `${ui.accent} font-medium`
                      : ui.secondary
                  }
                >
                  {phaseLabel(thread().phase)}
                </Text>
              </View>
              <View class="gap-1">
                <Text class={ui.muted}>Thread ID</Text>
                <Text class={`${ui.secondary} tabular-nums`}>{thread().id}</Text>
              </View>
              <View class="gap-1">
                <Text class={ui.muted}>Source</Text>
                <Text class={ui.secondary}>
                  {thread().source === "api" ? "Amp API (approval check)" : "Local amp CLI"}
                </Text>
              </View>
              <If when={thread().updatedAt}>
                {ts => (
                  <View class="gap-1">
                    <Text class={ui.muted}>Updated</Text>
                    <Text class={`${ui.secondary} tabular-nums`}>{ts()}</Text>
                  </View>
                )}
              </If>
              <View class="flex-1" />
              <Text class={ui.muted}>
                {thread().phase === "idle"
                  ? "Idle threads stay out of Dynamic Island."
                  : "Synced to Dynamic Island via bip.island."}
              </Text>
            </View>
          )}
        </If>
      </View>
    </View>
  );
}

mount(AmpExtensionApp);
