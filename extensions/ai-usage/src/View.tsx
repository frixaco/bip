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
    <View class={`${ui.surface} p-4 gap-3`}>
      <View class="flex-row items-center justify-between gap-2">
        <Text class={`${ui.title} font-medium`}>Limits Remaining</Text>
        <Text class={`${ui.secondary} flex-1 tabular-nums`} accessibilityLiveRegion="polite">{lastChecked()}</Text>
        <Button
          testID="ai-usage-refresh"
          accessibilityLabel="Refresh AI limits"
          disabled={loading()}
          onPress={() => void refresh(true)}
          class={`${ui.button} active:opacity-80`}
        >
          <Text class={ui.title}>{loading() ? "Refreshing…" : "Refresh Limits"}</Text>
        </Button>
      </View>

      <Scroll class="flex-1 mb-10" contentClass="gap-3">
        <If when={errorNote()}>
          {msg => <Text role="alert" class={`${ui.error} select-text`}>{msg()}</Text>}
        </If>
        <Each of={providers()} key={provider => provider.id}>
          {provider => {
            const primary = computed(() => provider().windows[0] ?? null);
            const hasData = () => provider().windows.length > 0;
            const rem = () => primary()?.remaining ?? 0;
            const isLow = () => hasData() && rem() <= lowThreshold();
            const stale = () => provider().status === "Stale";
            return (
              <View testID={`ai-provider-${provider().id}`} class={`${ui.card} p-4 flex-row items-center gap-4`}>
                <Ring
                  percent={hasData() ? rem() : 0}
                  size={48}
                  strokeWidth={3.5}
                  tone={!hasData() || stale() ? "muted" : isLow() ? "primary" : "foreground"}
                  trackTone={hasData() ? "divider" : "border"}
                  label={hasData() ? formatRing(rem()) : provider().status === "Checking…" ? "…" : "—"}
                  accessibilityLabel={
                    hasData() ? `${provider().name} ${formatRemaining(rem())} remaining` : provider().name
                  }
                />
                <View class="w-28 gap-1">
                  <Text role="header" class={`${ui.title} font-medium`}>{provider().name}</Text>
                  <If when={stale() || provider().error}>
                    <Text class={ui.error}>{provider().status}</Text>
                  </If>
                </View>
                <If
                  when={hasData()}
                  else={
                    <Text class={`${ui.secondary} flex-1 min-w-0 select-text`}>
                      {provider().configured
                        ? provider().error ?? provider().status
                        : "Add a Claude API key in Manage Extensions → Settings."}
                    </Text>
                  }
                >
                  <View class="flex-1 min-w-0 flex-row flex-wrap items-center gap-3">
                    <Each of={provider().windows} key={w => w.name}>
                      {win => {
                        const period = () => win().name === "7d" ? "Weekly" : win().name === "5h" ? "5-hour" : win().name;
                        const low = () => win().remaining <= lowThreshold();
                        return (
                          <View class="w-40 gap-1">
                            <Text class={`text-[13px] text-foreground tabular-nums ${low() ? "font-semibold" : "font-medium"}`}>
                              {`${period()} · ${formatRemaining(win().remaining)}`}
                            </Text>
                            <Text class={`${ui.secondary} tabular-nums`}>{formatReset(win().reset)}</Text>
                          </View>
                        );
                      }}
                    </Each>
                  </View>
                </If>
                <Button
                  testID={`ai-provider-open-${provider().id}`}
                  accessibilityLabel={`Open ${provider().name} usage in browser`}
                  onPress={() => openUrl(PROVIDER_URLS[provider().id])}
                  class={`${ui.button} active:opacity-80`}
                >
                  <Text class={ui.title}>Open in Browser</Text>
                </Button>
              </View>
            );
          }}
        </Each>
      </Scroll>
    </View>
  );
}

mount(AiUsageView);
