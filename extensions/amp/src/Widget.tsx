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

function AmpWidget() {
  const sharedSnap = bip.state<StoredThreads | null>("threads", null);
  const cachedSnap = signal<StoredThreads | null>(null);
  const loading = signal(false);

  const snapshot = computed<StoredThreads | null>(() => {
    const live = sharedSnap();
    if (isStoredThreads(live)) return live;
    return cachedSnap();
  });

  const threads = computed<AmpThread[]>(() => snapshot()?.threads ?? []);
  const waitingCount = computed(() => threads().filter(t => t.phase === "awaiting_approval").length);
  const workingCount = computed(() => threads().filter(t => t.phase === "working").length);
  const activeCount = computed(() => waitingCount() + workingCount());
  const topThread = computed(() => threads()[0] ?? null);

  let disposed = false;

  async function refresh(force = false) {
    if (disposed || loading()) return;
    const current = snapshot();
    if (!force && current && Date.now() - current.updatedAt < STALE_AFTER_MS) {
      return;
    }
    loading.set(true);
    try {
      const next = await pollThreads();
      if (!disposed) cachedSnap.set(next);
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

  const disposers: Array<() => void> = [];

  if (bip.surface.kind === "launcher") {
    void bip.launcher
      .setCardActions([
        { id: "open", label: "Open Amp Threads" },
        { id: "refresh", label: "Refresh Threads" },
      ])
      .catch(() => undefined);

    disposers.push(
      bip.launcher.onCardAction(id => {
        if (id === "open") {
          void bip.launcher.pushView("show");
        } else if (id === "refresh") {
          void refresh(true);
        }
      }),
    );
    disposers.push(
      bip.onPress(() => {
        void bip.launcher.pushView("show");
      }),
    );
  }

  void hydrate();

  cleanup(() => {
    disposed = true;
    for (const stop of disposers) stop();
  });

  if (bip.surface.kind === "island") {
    return (
      <View testID="amp-island-tile" class="flex-1 h-full p-3.5 gap-2">
        <View class="flex-row items-center justify-between gap-2">
          <Text class={ui.islandHeading}>Amp Threads</Text>
          <If when={activeCount() > 0}>
            <Text testID="amp-island-count" class="text-[11px] text-on-blackout/45 tabular-nums">
              {String(activeCount())}
            </Text>
          </If>
        </View>

        <If
          when={threads().length > 0}
          else={
            <View class="flex-1 items-center justify-center">
              <Text class="text-[12px] text-on-blackout/45">No active threads</Text>
            </View>
          }
        >
          <Scroll class="flex-1" contentClass="gap-1.5">
            <Each of={threads()} key={t => t.id}>
              {thread => {
                const needsApproval = () => thread().phase === "awaiting_approval";
                const isWorking = () => thread().phase === "working";
                return (
                  <Button
                    testID={`island-amp-${thread().id}`}
                    accessibilityLabel={`${thread().title}, ${phaseLabel(thread().phase)}`}
                    onPress={() => void bip.openUrl(threadUrl(thread().id))}
                    class="h-8 flex-row items-center justify-between gap-2 rounded-[9px] bg-on-blackout/5 hover:bg-on-blackout/10 px-2.5"
                  >
                    <Text class="flex-1 text-[12px] text-on-blackout line-clamp-1">
                      {thread().title}
                    </Text>
                    <Text
                      class={`text-[11px] line-clamp-1 ${
                        needsApproval()
                          ? "font-medium text-primary"
                          : isWorking()
                            ? "text-on-blackout/70"
                            : "text-on-blackout/45"
                      }`}
                    >
                      {phaseLabel(thread().phase)}
                    </Text>
                  </Button>
                );
              }}
            </Each>
          </Scroll>
        </If>
      </View>
    );
  }

  const summary = computed(() => {
    const waiting = waitingCount();
    const working = workingCount();
    if (waiting > 0 && working > 0) return `${waiting} awaiting · ${working} working`;
    if (waiting > 0) return `${waiting} awaiting`;
    if (working > 0) return `${working} working`;
    return threads().length > 0 ? `${threads().length} idle` : "Idle";
  });

  return (
    <Button
      testID="amp-launcher-card"
      accessibilityLabel={`Amp Threads. ${summary()}`}
      onPress={() => void bip.launcher.pushView("show")}
      class="flex-1 h-full px-3 py-2 justify-between rounded-[10px] hover:bg-secondary/50 focus-visible:bg-accent"
    >
      <View class="flex-row items-center justify-between gap-2">
        <Text class="text-[12px] font-medium text-foreground line-clamp-1">Amp Threads</Text>
        <Text
          class={`text-[11px] tabular-nums line-clamp-1 ${
            waitingCount() > 0 ? "font-medium text-primary" : "text-muted-foreground"
          }`}
        >
          {summary()}
        </Text>
      </View>
      <Text
        class={`text-[11px] line-clamp-1 ${
          topThread() ? "text-secondary-foreground" : "text-muted-foreground"
        }`}
      >
        {topThread()?.title ?? "No active threads"}
      </Text>
    </Button>
  );
}

mount(AmpWidget);
