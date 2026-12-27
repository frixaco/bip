import { Button, computed, mount, Ring, Scroll, Text, ui, View } from "@bip/api";
import { useAiUsage } from "./hook";
import {
  DEFAULT_PROVIDERS,
  formatRemaining,
  formatReset,
  formatRing,
  PROVIDER_URLS,
  type ProviderReport,
} from "./shared";

function AiUsageView() {
  const { snapshot, loading, lowThreshold, errorNote, refresh, openUrl } = useAiUsage();

  const providers = computed<ProviderReport[]>(() => snapshot()?.providers ?? DEFAULT_PROVIDERS);

  const lastChecked = computed(() => {
    const ts = snapshot()?.updatedAt ?? 0;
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
                        onPress={() => openUrl(PROVIDER_URLS[provider().id])}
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
