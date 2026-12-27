import { bip, Button, cleanup, computed, mount, Ring, signal, Text, ui, View } from "@bip/api";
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
  SHORT_DAYS,
  STALE_AFTER_MS,
  windowLabel,
  type ProviderReport,
  type StoredSnapshot,
} from "./shared";

const WIDGET_IDS = ["codex", "antigravity"] as const;

function AiUsageWidget() {
  const sharedSnap = bip.state<StoredSnapshot | null>("snapshot", null);
  const cachedSnap = signal<StoredSnapshot | null>(null);
  const loading = signal(false);
  const lowThreshold = signal(DEFAULT_LOW_THRESHOLD);

  const snapshot = computed<StoredSnapshot | null>(() => {
    const live = sharedSnap();
    if (isStoredSnapshot(live)) return live;
    return cachedSnap();
  });

  const widgetProviders = computed<ProviderReport[]>(() => {
    const list = snapshot()?.providers ?? DEFAULT_PROVIDERS;
    return WIDGET_IDS.map(id => {
      const found = list.find(p => p.id === id);
      if (found) return found;
      return {
        id,
        name: id === "codex" ? "Codex" : "Antigravity",
        windows: [],
        status: loading() ? "Checking…" : "Unavailable",
        error: null,
        configured: true,
      };
    });
  });

  let disposed = false;

  async function refresh(force = false) {
    if (disposed || loading()) return;
    const current = snapshot();
    if (!force && current && Date.now() - current.updatedAt < STALE_AFTER_MS) {
      return;
    }
    loading.set(true);
    try {
      const next = await refreshSnapshot(current?.providers);
      if (!disposed) cachedSnap.set(next);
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

  const disposers: Array<() => void> = [stopSettings];

  if (bip.surface.kind === "launcher") {
    void bip.launcher
      .setCardActions([
        { id: "codex", label: "Open Codex Usage", shortcut: "mod+1" },
        { id: "antigravity", label: "Open Antigravity Usage", shortcut: "mod+2" },
        { id: "refresh", label: "Refresh AI Limits" },
      ])
      .catch(() => undefined);

    disposers.push(
      bip.launcher.onCardAction(id => {
        if (id === "codex") {
          void bip.openUrl(PROVIDER_URLS.codex);
        } else if (id === "antigravity") {
          void bip.openUrl(PROVIDER_URLS.antigravity);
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
      <View testID="ai-usage-island-tile" class="flex-1 h-full p-3.5 gap-2.5">
        <Text class={ui.islandHeading}>AI Limits Remaining</Text>
        <View class="flex-1 justify-center gap-3">
          <Each of={widgetProviders()} key={entry => entry.id}>
            {entry => {
              const primary = () => entry().windows[0] ?? null;
              const secondary = () => entry().windows[1] ?? null;
              const hasData = () => entry().windows.length > 0;
              const rem = () => primary()?.remaining ?? 0;
              const isLow = () => hasData() && rem() <= lowThreshold();
              const subtitle = () => {
                const first = primary();
                if (first) {
                  const base = formatReset(first.reset);
                  const sec = secondary();
                  if (sec?.reset) {
                    const secDate = new Date(sec.reset * 1000);
                    return `${base} · ${SHORT_DAYS[secDate.getDay()]}`;
                  }
                  return base;
                }
                if (loading() && !snapshot()) return "Checking…";
                return entry().status;
              };
              const rightLabel = () => {
                const sec = secondary();
                if (sec) return `${formatRing(sec.remaining)} ${windowLabel(sec.name)}`;
                const first = primary();
                if (first) return windowLabel(first.name);
                return "";
              };
              return (
                <Button
                  testID={`island-${entry().id}`}
                  accessibilityLabel={
                    hasData()
                      ? `${entry().name}: ${formatRemaining(rem())} remaining. ${subtitle()}`
                      : `${entry().name}: ${subtitle()}`
                  }
                  onPress={() => void bip.openUrl(PROVIDER_URLS[entry().id])}
                  class="flex-row items-center gap-3 rounded-[10px] px-1.5 py-1 hover:bg-on-blackout/5 active:opacity-80"
                >
                  <Ring
                    testID={`island-ring-${entry().id}`}
                    percent={hasData() ? rem() : 0}
                    size={38}
                    strokeWidth={3}
                    tone={!hasData() ? "muted" : isLow() ? "primary" : "on-blackout"}
                    trackTone="island-border"
                    label={hasData() ? formatRing(rem()) : loading() && !snapshot() ? "…" : "—"}
                    accessibilityLabel={
                      hasData() ? `${entry().name} ${formatRemaining(rem())} remaining` : entry().name
                    }
                  />
                  <View class="flex-1 min-w-0 gap-0.5">
                    <View class="flex-row items-center justify-between gap-2">
                      <Text class={ui.islandTitle}>{entry().name}</Text>
                      <If when={rightLabel()}>
                        {text => (
                          <Text class="text-[11px] text-on-blackout/55 tabular-nums line-clamp-1">
                            {text()}
                          </Text>
                        )}
                      </If>
                    </View>
                    <Text class={`${ui.islandMuted} tabular-nums`}>{subtitle()}</Text>
                  </View>
                </Button>
              );
            }}
          </Each>
        </View>
      </View>
    );
  }

  return (
    <View testID="ai-usage-launcher-card" class="flex-1 h-full flex-row items-center">
      <Each of={widgetProviders()} key={entry => entry.id}>
        {(entry, index) => {
          const primary = () => entry().windows[0] ?? null;
          const secondary = () => entry().windows[1] ?? null;
          const hasData = () => entry().windows.length > 0;
          const rem = () => primary()?.remaining ?? 0;
          const isLow = () => hasData() && rem() <= lowThreshold();
          const stale = () => entry().status === "Stale";
          const detail = () => {
            const first = primary();
            if (!first) return loading() && !snapshot() ? "Checking…" : entry().status;
            return `Left · ${formatReset(first.reset).toLowerCase()}`;
          };
          const rightMeta = () => {
            if (stale()) return "Stale";
            const sec = secondary();
            if (sec) return `${formatRing(sec.remaining)} ${windowLabel(sec.name)}`;
            return "";
          };
          return (
            <View class="flex-1 min-w-0 h-full flex-row items-center">
              <If when={index() > 0}>
                <View class="w-px h-10 bg-divider" />
              </If>
              <Button
                testID={`widget-${entry().id}`}
                accessibilityLabel={
                  hasData()
                    ? `Open ${entry().name} usage, ${formatRemaining(rem())} remaining. ${detail()}`
                    : `Open ${entry().name} usage. ${detail()}`
                }
                onPress={() => void bip.openUrl(PROVIDER_URLS[entry().id])}
                class="flex-1 min-w-0 h-full flex-row items-center gap-2.5 px-2.5 rounded-[10px] hover:bg-secondary/50 focus-visible:bg-accent"
              >
                <Ring
                  testID={`widget-${entry().id}-ring`}
                  percent={hasData() ? rem() : 0}
                  size={38}
                  strokeWidth={3.5}
                  tone={!hasData() ? "muted" : isLow() ? "primary" : "foreground"}
                  trackTone="divider"
                  label={hasData() ? formatRing(rem()) : loading() && !snapshot() ? "…" : "—"}
                  accessibilityLabel={
                    hasData() ? `${entry().name} ${formatRemaining(rem())} remaining` : entry().name
                  }
                />
                <View class="flex-1 min-w-0 justify-center gap-0.5">
                  <View class="flex-row items-center justify-between gap-1.5">
                    <Text class="text-[12.5px] font-medium text-foreground line-clamp-1">
                      {entry().name}
                    </Text>
                    <If when={rightMeta()}>
                      {meta => (
                        <Text class={`text-[11px] tabular-nums line-clamp-1 ${stale() ? "text-destructive" : "text-muted-foreground"}`}>
                          {meta()}
                        </Text>
                      )}
                    </If>
                  </View>
                  <Text class="text-[11px] text-muted-foreground tabular-nums line-clamp-1">
                    {detail()}
                  </Text>
                </View>
              </Button>
            </View>
          );
        }}
      </Each>
    </View>
  );
}

mount(AiUsageWidget);
