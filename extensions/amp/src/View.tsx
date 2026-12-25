import { bip, Button, cleanup, computed, mount, Scroll, signal, Text, ui, View } from "@bip/api";
import {
  isStoredThreads,
  phaseLabel,
  pollThreads,
  STALE_AFTER_MS,
  threadUrl,
  type AmpThread,
  type StoredThreads,
} from "./shared";

function AmpView() {
  const sharedSnap = bip.state<StoredThreads | null>("threads", null);
  const cachedSnap = signal<StoredThreads | null>(null);
  const selectedId = signal<string | null>(null);
  const loading = signal(false);
  const localError = signal<string | null>(null);

  const snapshot = computed<StoredThreads | null>(() => {
    const live = sharedSnap();
    if (isStoredThreads(live)) return live;
    return cachedSnap();
  });

  const threads = computed<AmpThread[]>(() => snapshot()?.threads ?? []);
  const waitingCount = computed(() => threads().filter(t => t.phase === "awaiting_approval").length);
  const workingCount = computed(() => threads().filter(t => t.phase === "working").length);
  const errorNote = computed(() => localError() ?? snapshot()?.error ?? null);

  const selectedThread = computed(() => {
    const id = selectedId();
    const all = threads();
    return (id ? all.find(t => t.id === id) : undefined) ?? all[0] ?? null;
  });

  let disposed = false;

  async function refresh(force = false) {
    if (disposed || loading()) return;
    const current = snapshot();
    if (!force && current && Date.now() - current.updatedAt < STALE_AFTER_MS) {
      return;
    }
    loading.set(true);
    localError.set(null);
    try {
      const next = await pollThreads();
      if (!disposed) cachedSnap.set(next);
    } catch (error) {
      if (!disposed) localError.set(String(error));
    } finally {
      if (!disposed) loading.set(false);
    }
  }

  async function hydrate() {
    const stored = await bip.storage.get<StoredThreads>("threads").catch(() => undefined);
    if (disposed) return;
    if (isStoredThreads(stored)) {
      cachedSnap.set(stored);
      if (Date.now() - stored.updatedAt >= STALE_AFTER_MS) {
        void refresh(true);
      }
      return;
    }
    const live = snapshot();
    if (!live || Date.now() - live.updatedAt >= STALE_AFTER_MS) {
      void refresh(true);
    }
  }

  void hydrate();

  cleanup(() => {
    disposed = true;
  });

  return (
    <View class={`${ui.surface} p-3 gap-2.5`}>
      <View class="flex-row items-center justify-between gap-2">
        <View class="gap-0.5">
          <Text class={`${ui.title} font-medium`}>Amp Threads</Text>
          <Text class={`${ui.muted} tabular-nums`}>
            {`${waitingCount()} needs approval · ${workingCount()} working · ${threads().length} total`}
          </Text>
        </View>
        <Button
          testID="amp-refresh"
          accessibilityLabel="Refresh Amp threads"
          disabled={loading()}
          onPress={() => void refresh(true)}
          class={ui.button}
        >
          <Text class={ui.title}>{loading() ? "Syncing…" : "Refresh"}</Text>
        </Button>
      </View>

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
                  Threads from the amp CLI and API approval checks appear here and sync to Dynamic Island.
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
              <Button
                testID="amp-open-browser"
                accessibilityLabel={`Open ${thread().title} in browser`}
                onPress={() => void bip.openUrl(threadUrl(thread().id))}
                class={ui.button}
              >
                <Text class={ui.title}>Open in Browser</Text>
              </Button>
              <Text class={ui.muted}>
                {thread().phase === "idle"
                  ? "Idle threads stay out of Dynamic Island."
                  : "Synced to Dynamic Island via bip.island."}
              </Text>
            </View>
          )}
        </If>
      </View>

      <Text class={ui.muted}>
        Configure your optional Amp API token and agent sounds in Manage Extensions → Settings.
      </Text>
    </View>
  );
}

mount(AmpView);
