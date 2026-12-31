import { bip, Button, Canvas, cleanup, computed, mount, signal, Text, token, View } from "@bip/api";
import { useAiUsage } from "./hook";
import {
  DEFAULT_PROVIDERS,
  formatCountdown,
  formatRemaining,
  formatRing,
  PROVIDER_URLS,
  SHORT_DAYS,
  windowLabel,
} from "./format";

const island = bip.surface.kind === "island";
const ink = island ? "text-on-blackout" : "text-foreground";
const detail = island ? "text-on-blackout/65" : "text-secondary-foreground";
const widgetProviders = DEFAULT_PROVIDERS.filter(p => p.id === "codex" || p.id === "antigravity");

function ResetClock(p: { highlighted: boolean }) {
  return <Canvas class="size-3" draw={cx => {
    cx.strokeStyle = token(island ? "on-blackout" : "foreground");
    cx.globalAlpha = p.highlighted ? 1 : 0.7;
    cx.lineCap = "round";
    cx.lineJoin = "round";
    cx.lineWidth = 1.1;
    cx.beginPath();
    cx.arc(6, 6, 4.7, 0, 2 * Math.PI);
    cx.moveTo(6, 3.2);
    cx.lineTo(6, 6.2);
    cx.lineTo(7.8, 7.2);
    cx.stroke();
  }} />;
}

function Dial(p: {
  size: number;
  remaining?: number;
  muted: boolean;
  low: boolean;
  hovering: boolean;
  checking: boolean;
}) {
  const label = () => p.remaining == null ? (p.checking ? "…" : "—") : formatRing(p.remaining).slice(0, -1);
  const font = () => p.size * (label().length === 3 ? 0.24 : 0.29);
  const color = () => {
    if (p.hovering) return island ? "text-blackout" : "text-surface-opaque";
    if (p.muted) return detail;
    return p.low ? "text-quota-warning" : ink;
  };
  return (
    <View class="items-center justify-center" style={{ width: p.size, height: p.size }}>
      <Canvas
        class="absolute inset-0"
        draw={(cx, { width, height }) => {
          // Each mark represents two points of quota. Shorten only the last partial mark.
          const filled = (p.remaining ?? 0) / 2;
          const stroke = token(island ? "on-blackout" : "foreground");
          const radius = Math.min(width, height) / 2;
          cx.translate(width / 2, height / 2);
          cx.scale(radius / 27, radius / 27);
          cx.lineCap = "round";
          cx.lineWidth = 1.72;
          for (const track of [true, false]) {
            cx.strokeStyle = !track && p.low ? token("primary") : stroke;
            cx.globalAlpha = track ? 0.17 : p.muted ? 0.55 : 1;
            cx.beginPath();
            for (let i = 0; i < 50; i++) {
              const fraction = track ? 1 : Math.min(1, filled - i);
              if (fraction <= 0) break;
              const angle = (i + 0.5) * Math.PI / 25;
              const x = Math.sin(angle), y = -Math.cos(angle);
              const inner = 25.55 - 4.5 * fraction;
              cx.moveTo(25.55 * x, 25.55 * y);
              cx.lineTo(inner * x, inner * y);
            }
            cx.stroke();
          }
        }}
      />
      <View
        class={`rounded-full flex-row items-center justify-center ${p.hovering ? island ? "bg-on-blackout" : "bg-foreground" : ""}`}
        style={{ width: p.size * 0.72, height: p.size * 0.72 }}
      >
        <Text class={`font-semibold tabular-nums ${color()}`} style={{ fontSize: font() }}>{label()}</Text>
        <If when={p.remaining != null}>
          <Text class={`font-semibold pt-0.5 ${color()}`} style={{ fontSize: font() * 0.7 }}>%</Text>
        </If>
      </View>
    </View>
  );
}

function AiUsageWidget() {
  const { snapshot, loading, lowThreshold, refresh, openUrl } = useAiUsage();
  const providers = computed(() => {
    const reports = snapshot()?.providers;
    if (!reports) return widgetProviders;
    return widgetProviders.map(provider => reports.find(p => p.id === provider.id) ?? {
      ...provider, status: loading() ? "Checking…" : "Unavailable",
    });
  });
  const weeklyColumn = () => providers().some(p => p.windows[1]?.name === "7d") &&
    providers().every(p => !p.windows[1] || p.windows[1].name === "7d");

  if (!island) {
    void bip.launcher.setCardActions([
      { id: "codex", label: "Open Codex Usage", shortcut: "mod+1" },
      { id: "antigravity", label: "Open Antigravity Usage", shortcut: "mod+2" },
      { id: "refresh", label: "Refresh AI Limits" },
    ]).catch(() => undefined);
    cleanup(bip.launcher.onCardAction(id => {
      if (id === "codex" || id === "antigravity") openUrl(PROVIDER_URLS[id]);
      if (id === "refresh") void refresh(true);
    }));
    cleanup(bip.onPress(() => {
      void bip.launcher.pushView("show").catch(() => undefined);
    }));
  }

  // The launcher can resize a live card from three to twelve columns.
  const width = signal(476);
  const narrow = () => !island && width() < 220;
  const stacked = () => !island && width() < 285;
  const compact = () => !island && width() < 330;
  const wide = () => !island && width() >= 450;
  const size = () => island ? 48 : stacked() ? 36 : compact() ? 41 : wide() ? 53 : 46;
  const buttonLayout = () => {
    if (island) return "flex-row gap-3";
    if (stacked()) return "justify-center gap-0.5";
    return wide() ? "flex-row gap-3 px-3" : "flex-row gap-1.5 px-1.5";
  };
  return (
    <View
      testID={island ? "ai-usage-island-tile" : "ai-usage-launcher-card"}
      class={`flex-1 h-full ${island ? "p-3.5" : "flex-row"}`}
      onLayout={({ bounds }) => width.set(bounds.size.width)}
    >
      <If when={island}>
        <View class="flex-row justify-between mb-1">
          <Text class={`text-[11px] font-medium ${detail}`}>AI Limits Remaining</Text>
          <If when={weeklyColumn()}><Text class={`text-[11px] font-medium ${detail}`}>Weekly</Text></If>
        </View>
      </If>
      <Each of={providers()} key={provider => provider.id}>
        {entry => {
          const hovering = signal(false);
          const primary = () => entry().windows[0];
          const secondary = () => entry().windows[1];
          const stale = () => entry().status === "Stale";
          const countdown = computed(() => stale() ? null : formatCountdown(primary()?.reset ?? null));
          const status = () => !primary() || stale() ? entry().status : "Not started";
          const subtitle = () => {
            const reset = countdown();
            if (!reset) return status();
            const time = narrow() ? reset.split(" ")[0] : reset;
            if (primary().name === "7d" && !secondary()) return `Weekly · ${time}`;
            if (stacked() && secondary()?.name === "7d") return `${time} · 7d ${formatRing(secondary().remaining)}`;
            return time;
          };
          const extra = () => {
            const next = secondary();
            if (!next) return "";
            if (island && weeklyColumn()) return formatRing(next.remaining);
            return `${formatRing(next.remaining)} ${windowLabel(next.name)}`;
          };
          const day = () => {
            const seconds = secondary()?.reset;
            return seconds && !stale() ? SHORT_DAYS[new Date(seconds * 1000).getDay()] : "";
          };
          const description = () => {
            const first = primary(), next = secondary();
            const action = `Open ${entry().name} usage`;
            if (!first) return `${action}. ${status()}`;
            const reset = countdown() ? `Resets in ${countdown()}` : status();
            const value = `${action}, ${formatRemaining(first.remaining)} remaining (${windowLabel(first.name)}). ${reset}`;
            if (!next) return value;
            return `${value}. ${formatRemaining(next.remaining)} ${windowLabel(next.name)}${day() ? `, resets ${day()}` : ""}`;
          };
          const meta = () => `tabular-nums line-clamp-1 ${stacked() ? "text-[10.5px]" : "text-[11px]"} ${hovering() ? ink : detail}`;
          return (
            <Button
              testID={`${island ? "island" : "widget"}-${entry().id}`}
              accessibilityLabel={description()}
              onPress={() => openUrl(PROVIDER_URLS[entry().id])}
              onMouseEnter={() => hovering.set(true)}
              onMouseLeave={() => hovering.set(false)}
              class={`flex-1 min-w-0 items-center rounded-[10px] border border-transparent focus-visible:border-ring active:opacity-80 ${buttonLayout()}`}
            >
              <Dial size={size()} remaining={primary()?.remaining} hovering={hovering()}
                low={!stale() && primary()?.remaining <= lowThreshold()} muted={!primary() || stale()}
                checking={entry().status === "Checking…"} />
              <View class={stacked() ? "items-center w-full" : `flex-1 min-w-0 ${island || wide() ? "gap-1" : "gap-0.5"}`}>
                <View class="flex-row items-center gap-1">
                  <Text class={`font-semibold line-clamp-1 ${ink} ${wide() ? "text-[14px]" : compact() ? "text-[12px]" : "text-[13px]"}`}>
                    {entry().name}
                  </Text>
                  <If when={hovering() && !compact()}><Text class={`text-[12px] ${detail}`}>↗</Text></If>
                </View>
                <View class={wide() ? "flex-row items-center gap-3" : stacked() ? "w-full items-center" : "gap-0.5"}>
                  <View class="flex-row items-center gap-1 max-w-full">
                    <If when={countdown() && !stacked()}><ResetClock highlighted={hovering()} /></If>
                    <Text class={`shrink ${meta()}`}>{subtitle()}</Text>
                  </View>
                  <If when={!island && !stacked() && extra()}>
                    <Text class={`shrink ${meta()}`}>{extra()}</Text>
                  </If>
                </View>
              </View>
              <If when={island && extra()}>
                <View class="items-end gap-1 max-w-24">
                  <Text class={`text-[13px] font-medium tabular-nums line-clamp-1 ${ink}`}>{extra()}</Text>
                  <If when={day()}>{text => <Text class={meta()}>{text()}</Text>}</If>
                </View>
              </If>
            </Button>
          );
        }}
      </Each>
    </View>
  );
}

mount(AiUsageWidget);
