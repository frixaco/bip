import { bip, Button, cleanup, computed, mount, Ring, Scroll, signal, Text, ui, View } from "@bip/api";
import {
  DEFAULT_LOW_THRESHOLD,
  DEFAULT_PROVIDERS,
  formatRemaining,
  formatReset,
  formatRing,
  isStoredSnapshot,
  parseThreshold,
  PROVIDER_URLS,
  refreshSnapshot,
  STALE_AFTER_MS,
  type ProviderReport,
  type StoredSnapshot,
} from "./shared";

function AiUsageView() {
  const sharedSnap = bip.state<StoredSnapshot | null>("snapshot", null);
  const cachedSnap = signal<StoredSnapshot | null>(null);
  const loading = signal(false);
  const lowThreshold = signal(DEFAULT_LOW_THRESHOLD);
  const errorNote = signal<string | null>(null);

  const snapshot = computed<StoredSnapshot | null>(() => {
    const live = sharedSnap();
    if (isStoredSnapshot(live)) return live;
    return cachedSnap();
  });

  const providers = computed<ProviderReport[]>(() => snapshot()?.providers ?? DEFAULT_PROVIDERS);

  const lastChecked = computed(() => {
    const ts = snapshot()?.updatedAt ?? 0;
    if (!ts) return "Not checked yet";
    const d = new Date(ts);
    const pad = (n: number) => String(n).padStart(2, "0");
    return `Updated ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  });

  let disposed = false;

  async function refresh(force = false) {
    if (disposed || loading()) return;
    const current = snapshot();
    if (!force && current && Date.now() - current.updatedAt < STALE_AFTER_MS) {
      return;
    }
    loading.set(true);
    errorNote.set(null);
    try {
      const next = await refreshSnapshot(current?.providers);
      if (!disposed) cachedSnap.set(next);
    } catch (error) {
      if (!disposed) errorNote.set(String(error));
    } finally {
      if (!disposed) loading.set(false);
    }
  }

  async function hydrate() {
    const [stored, warningSetting] = await Promise.all([
      bip.storage.get<StoredSnapshot>("snapshot").catch(() => undefined),
      bip.settings.get("limit_warning", String(DEFAULT_LOW_THRESHOLD)).catch(() => String(DEFAULT_LOW_THRESHOLD)),
    ]);
    if (disposed) return;
    lowThreshold.set(parseThreshold(warningSetting));
    if (isStoredSnapshot(stored)) {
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

  const stopSettings = bip.settings.onChange(settings => {
    if ("limit_warning" in settings) {
      lowThreshold.set(parseThreshold(settings.limit_warning));
    }
  });

  void hydrate();

  cleanup(() => {
    disposed = true;
    stopSettings();
  });

  return (
    <View class={`${ui.surface} p-3 gap-2.5`}>
      <View class="flex-row items-center justify-between gap-2">
        <View class="gap-0.5">
          <Text class={`${ui.title} font-medium`}>AI Limits Remaining</Text>
          <Text class={`${ui.muted} tabular-nums`}>
            {loading() ? "Refreshing quotas…" : lastChecked()}
          </Text>
        </View>
        <Button
          testID="ai-usage-refresh"
          accessibilityLabel="Refresh AI limits"
          disabled={loading()}
          onPress={() => void refresh(true)}
          class={ui.button}
        >
          <Text class={ui.title}>{loading() ? "Refreshing…" : "Refresh"}</Text>
        </Button>
      </View>

      <If when={errorNote()}>
        {msg => <Text class={ui.error}>{msg()}</Text>}
      </If>

      <Scroll class="flex-1" contentClass="gap-2">
        <Each of={providers()} key={provider => provider.id}>
          {provider => {
            const primary = computed(() => provider().windows[0] ?? null);
            const hasData = () => provider().windows.length > 0;
            const rem = () => primary()?.remaining ?? 0;
            const isLow = () => hasData() && rem() <= lowThreshold();
            const stale = () => provider().status === "Stale";
            return (
              <View testID={`ai-provider-${provider().id}`} class={`${ui.card} p-3 flex-row items-center gap-3`}>
                <Ring
                  percent={hasData() ? rem() : 0}
                  size={44}
                  strokeWidth={3.5}
                  tone={!hasData() ? "muted" : isLow() ? "primary" : "foreground"}
                  trackTone="divider"
                  label={hasData() ? formatRing(rem()) : "—"}
                  accessibilityLabel={
                    hasData() ? `${provider().name} ${formatRemaining(rem())} remaining` : provider().name
                  }
                />
                <View class="flex-1 min-w-0 gap-1.5">
                  <View class="flex-row items-center justify-between gap-2">
                    <Text class={`${ui.title} font-medium`}>{provider().name}</Text>
                    <View class="flex-row items-center gap-2">
                      <Text class={stale() ? ui.error : ui.muted}>{provider().status}</Text>
                      <Button
                        testID={`ai-provider-open-${provider().id}`}
                        accessibilityLabel={`Open ${provider().name} usage in browser`}
                        onPress={() => void bip.openUrl(PROVIDER_URLS[provider().id])}
                        class="h-6 px-2 rounded-[7px] items-center justify-center border border-border bg-secondary hover:bg-accent focus-visible:bg-accent"
                      >
                        <Text class="text-[11px] text-secondary-foreground">Open</Text>
                      </Button>
                    </View>
                  </View>
                  <If
                    when={provider().windows.length > 0}
                    else={
                      <Text class={ui.muted}>
                        {provider().configured
                          ? provider().error ?? "No active quota windows"
                          : "Add an optional Claude API key in Manage Extensions → Settings."}
                      </Text>
                    }
                  >
                    <View class="flex-row flex-wrap items-center gap-2">
                      <Each of={provider().windows} key={w => `${provider().id}-${w.name}`}>
                        {win => {
                          const low = () => win().remaining <= lowThreshold();
                          return (
                            <View
                              class={`${ui.pill} ${
                                low() ? "bg-primary-soft border-primary-border" : ""
                              }`}
                            >
                              <Text
                                class={`text-[11px] font-medium tabular-nums ${
                                  low() ? "text-primary" : "text-foreground"
                                }`}
                              >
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
                </View>
              </View>
            );
          }}
        </Each>
      </Scroll>

      <Text class={ui.muted}>
        Configure an optional Claude API key and low-quota threshold in Manage Extensions → Settings.
      </Text>
    </View>
  );
}

mount(AiUsageView);
