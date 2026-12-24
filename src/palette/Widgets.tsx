import { Scroll, Text, View, computed, effect, keymap, linkedSignal, signal } from "nsh";
import { Button, Switch, Tooltip } from "nsh/base";
import { Bip, ExtensionSurface } from "bip-native";
import { columnAcross, type CardAction } from "../state/cards";
import { limitLabel, limitStatus, resetTime, usageProviders, type Limit } from "../state/limits";
import { useLimits, useMedia, type SharedFeed, type Track } from "../state/media";
import { power, runPower } from "../state/power";

const limitsId = "ai-usage/limits";
const playerId = "now-playing";
const powerId = "keep-awake";

function Provider(p: {
  id: string; name: string; shortcut: string; usage: SharedFeed<Limit[]>; compact: boolean; open: () => void;
}) {
  const stale = () => !!p.usage.error() && !!p.usage()?.length;
  const status = () => p.usage.loading() ? "Checking…" : limitStatus(p.usage.error());
  return <View class="flex-1 min-w-0 overflow-hidden">
    <Button testID={`widget-${p.id}`} accessibilityLabel={`Open ${p.name} usage${stale() ? ". Refresh failed" : ""}`} onPress={p.open}
      class="h-6 flex-row items-center justify-between px-2 focus-visible:bg-accent">
      <Text class="text-[11px] text-foreground">{p.name}</Text>
      <If when={stale()}><Text class="text-[10px] text-destructive">{p.compact ? "!" : "Stale"}</Text></If>
      <If when={!p.compact}><Text class="text-[10px] text-muted-foreground">{keymap.label(p.shortcut)}</Text></If>
    </Button>
    <If when={p.usage()?.length} else={
      <Button testID={`widget-${p.id}-status`} accessibilityLabel={`${p.name}: ${status()}. Open usage`}
        onPress={p.open} class="flex-1 items-center justify-center px-1 focus-visible:bg-accent">
        <Text class="line-clamp-1 text-[11px] text-muted-foreground">{status()}</Text>
      </Button>
    }>
      <Scroll horizontal scrollbar={false} keyboardShouldPersistTaps="always"
        testID={`widget-${p.id}-limits`} accessibilityLabel={`${p.name} limits`} class="flex-1" contentClass="flex-row grow">
        <Each of={p.usage()} key={limit => `${limit.name}:${limit.reset}`}>{limit => {
          const reading = computed(() => limitLabel(limit(), p.compact));
          const usage = () => `${stale() ? "Last known: " : ""}${p.name} ${limit().name}: ${limit().used}% used`;
          const reset = () => limit().reset ? `Resets ${resetTime(limit().reset)}` : "Not started";
          return <Button testID={`widget-${p.id}-${limit().name}`} onPress={p.open}
            accessibilityLabel={`${usage()}. ${reset()}`} accessibilityHint={`Open ${p.name} usage`}
            tooltip={<Tooltip><Text class="border border-border bg-popover px-2 py-1 text-[11px] text-foreground">{`${reset()}\n${usage()}`}</Text></Tooltip>}
            class="grow shrink-0 min-w-12 items-center justify-center px-1 focus-visible:bg-accent">
            <Text class="line-clamp-1 text-[11px] text-foreground">{reading().label}</Text>
            <Text class="line-clamp-1 text-[10px] text-muted-foreground">{reading().detail}</Text>
          </Button>;
        }}</Each>
      </Scroll>
    </If>
  </View>;
}

function KeepAwake(p: { toggle: () => void }) {
  const detail = () => [power().label, power().active && power().lid && "Lid may close", power().warning].filter(Boolean).join(" · ");
  return <Switch testID="widget-keep-awake-toggle" accessibilityLabel="Keep Awake" accessibilityHint={detail()}
    checked={power().active} onChange={p.toggle}
    class="flex-1 flex-row-reverse items-center gap-2 px-2 focus-visible:bg-accent"
    trackClass="w-8 h-4 p-0.5 border border-border bg-keycap checked:bg-primary"
    thumbClass="size-2.5 bg-background checked:translate-x-3.5">
    <View class="flex-1 min-w-0">
      <Text class="line-clamp-1 text-[12px] text-foreground">Keep Awake</Text>
      <Text class="line-clamp-1 tabular-nums text-[11px] text-muted-foreground">{power().label}</Text>
    </View>
  </Switch>;
}

function Player(p: { track?: Track; status: string; checking: boolean; toggling: boolean; press: (action: string) => void }) {
  const app = () => p.track?.app.trim();
  const title = () => p.track?.title.trim() || app() || "Now Playing";
  const detail = () => p.track ? p.track.artist.trim() || (app() && app() !== title() ? app() : p.track.playing ? "Playing" : "Paused") : p.status;
  const description = () => p.track ? `${title()}\n${detail()}` : p.checking ? p.status : `${p.status}. Refresh Now Playing`;
  return <View class="flex-1 flex-row items-center">
    <Button onPress={() => p.press("open")} testID="widget-media-open" disabled={p.checking} busy={p.checking}
      accessibilityLabel={p.track ? `Open ${app() || "player"}: ${description()}` : description()}
      class="flex-1 min-w-0 justify-center px-2 h-full focus-visible:bg-accent">
      <Text class="line-clamp-1 text-[12px] text-foreground">{title()}</Text>
      <Text class="line-clamp-1 text-[11px] text-muted-foreground">{detail()}</Text>
    </Button>
    <If when={p.track}>{track => (
      <View class="flex-row items-center gap-0.5 pr-1">
        <Each of={["previous", track().playing ? "pause" : "play", "next"] as const}>{action => (
          <Button testID={`widget-media-${action()}`} onPress={() => p.press(action())}
            disabled={p.toggling && (action() === "pause" || action() === "play")}
            accessibilityLabel={action()[0].toUpperCase() + action().slice(1)}
            class="h-6 px-1.5 items-center justify-center border border-border disabled:opacity-50 focus-visible:bg-accent">
            <Text class="text-[11px] text-foreground">{action() === "previous" ? "‹" : action() === "next" ? "›" : action() === "pause" ? "‖" : "▶"}</Text>
          </Button>
        )}</Each>
      </View>
    )}</If>
  </View>;
}

export function Widgets(p: {
  rows: string[][]; visible: boolean; active: boolean; selected: number; select: (index: number) => void;
  onReady: (controls: (id: string) => CardAction[]) => void;
  settings: () => void; error: (message: string) => void; hide: () => void; connect: boolean;
}) {
  const grid = computed(() => {
    let index = 0;
    return p.rows.map((row, y) => row.map((spec, x) => {
      const split = spec.lastIndexOf(":");
      return { id: spec.slice(0, split), span: Number(spec.slice(split + 1)), x, y, index: index++ };
    }));
  });
  const cards = computed(() => grid().flat());
  const selected = computed(() => cards()[p.selected]);
  const hasLimits = computed(() => p.visible && cards().some(c => c.id === limitsId));
  const hasPlayer = computed(() => p.visible && cards().some(c => c.id === playerId));
  const media = useMedia(hasPlayer);
  const track = () => media.error() ? undefined : media() ?? undefined;
  const checking = () => !track() && media() !== null && media.loading();
  const status = () => checking() ? "Checking…" : media.error() ? "Unavailable" : "Nothing playing";
  const toggling = linkedSignal(() => { track(); return false; });
  const providers = usageProviders.map(provider => ({
    ...provider,
    usage: useLimits(provider.id, () => hasLimits() && p.connect),
  }));

  let running = false;
  let session = 0;
  effect(() => {
    if (p.active) return () => { session++; running = false; };
  });

  async function press(action: string, value?: string) {
    if (!p.active || running) return;
    const provider = providers.some(provider => provider.id === action);
    const toggle = action === "play" || action === "pause";
    if (toggle && toggling()) return;
    if (action === "settings" || (provider && !p.connect)) return p.settings();
    const started = session;
    running = true;
    try {
      if (action === "toggle" || action === "start" || action === "extend") {
        p.error("");
        await runPower(action, value);
        return;
      }
      if (!provider && !track()) {
        if (!media.loading()) media.refetch();
        return;
      }
      if (provider) await Bip.provider(action);
      else await Bip.media(action);
      if (started !== session) return;
      if (provider || action === "open") p.hide();
      else if (hasPlayer()) {
        if (toggle) toggling.set(true);
        media.refetch();
      }
    } catch (e) {
      if (started === session) p.error(String(e));
    } finally {
      if (started === session) running = false;
    }
  }

  function move(dx: number, dy: number) {
    const card = selected();
    if (!card) return;
    if (dx) {
      const next = cards()[card.index + dx];
      if (next?.y === card.y) p.select(next.index);
    } else if (card.y + dy >= 0) {
      const y = card.y + dy;
      p.select(grid()[y]?.[columnAcross(p.rows[card.y], card.x, p.rows[y])].index ?? -1);
    }
  }

  effect(() => {
    if (!p.active || !hasLimits()) return;
    for (const provider of providers) {
      if (p.connect && selected()?.id === limitsId && provider !== providers[0]) continue;
      keymap.bind(provider.shortcut, () => press(provider.id), { when: "always" });
    }
  });
  const activations = signal<Record<number, number>>({});
  function open(id: string) {
    if (id === powerId) return press("toggle");
    if (id === playerId || id === limitsId) return press(id === playerId ? "open" : providers[0].id);
    const index = p.selected;
    activations.update(all => ({ ...all, [index]: (all[index] ?? 0) + 1 }));
  }
  const powerMode = computed(() => !power().active ? "off" : power().remaining === null ? "on" : "timed");
  p.onReady(id => {
    const primary = (label: string): CardAction => ({ id: "open", label, shortcut: "enter", run: () => open(id) });
    if (id === powerId) {
      const mode = powerMode();
      const actions = [primary(mode === "off" ? "Start Keep Awake" : "Stop Keep Awake")];
      if (mode === "off") actions.push({ id: "start", label: "Keep Awake for 2 Hours", run: () => press("start", "2h") });
      if (mode === "timed") actions.push({ id: "extend", label: "Extend by 30 Minutes", run: () => press("extend", "30m") });
      return actions;
    }
    if (id === limitsId) {
      if (!p.connect) return [primary("Set Up AI Limits")];
      return providers.map(({ id, name, shortcut }, i) => i === 0 ? primary(`Open ${name} Usage`) :
        { id: "globe", label: `Open ${name} Usage`, shortcut, run: () => press(id) });
    }
    if (id !== playerId) return [primary("Open Widget")];
    const current = track();
    if (!current) return [primary(checking() ? "Checking Now Playing…" : "Refresh Now Playing")];
    return [
      primary("Open Player"),
      current.playing ? { id: "pause", label: "Pause", run: () => press("pause") }
        : { id: "play", label: "Play", run: () => press("play") },
      { id: "previous", label: "Previous Track", run: () => press("previous") },
      { id: "next", label: "Next Track", run: () => press("next") },
      { id: "refresh", label: "Refresh Now Playing", run: () => media.refetch() },
    ];
  });
  const navigating = computed(() => p.active && !!selected());
  effect(() => {
    if (!navigating()) return;
    keymap.bind({ left: () => move(-1, 0), right: () => move(1, 0), up: () => move(0, -1), down: () => move(0, 1) },
      { when: "always", overFocused: true, repeat: true });
    keymap.bind("enter", () => {
      const id = selected()?.id;
      if (id) open(id);
    }, { when: "always", overFocused: true });
  });

  return <View class="px-2 pt-2 gap-1.5">
    <Each of={grid()}>{row => (
      <View class="h-14 flex-row gap-1.5">
        <Each of={row()}>{card => (
          <View style={{ flex: card().span }} testID={`widget-${card().id}`}
            accessibilityState={{ selected: p.selected === card().index }}
            class="min-w-0 overflow-hidden border border-border bg-background selected:bg-accent selected:border-primary">
            <If when={p.visible && card().id === powerId}>
              <KeepAwake toggle={() => { p.select(card().index); void open(powerId); }} />
            </If>
            <If when={card().id === playerId}>
              <Player track={track()} status={status()} checking={checking()} toggling={toggling()}
                press={action => { p.select(card().index); void press(action); }} />
            </If>
            <If when={card().id === limitsId}>
              <If when={p.connect} else={
                <Button testID="widget-enable-limits" accessibilityLabel="Enable AI limits in Settings"
                  class="flex-1 justify-center px-2 focus-visible:bg-accent" onPress={() => press("settings")}>
                  <Text class="text-[12px] text-foreground">AI limits</Text>
                  <Text class="text-[11px] text-muted-foreground">{card().span >= 6 ? "Codex and Antigravity · Enable…" : "Enable in Settings"}</Text>
                </Button>
              }>
                <View class="flex-1 flex-row">
                  <Each of={providers}>{(provider, i) => <>
                    <If when={i() > 0}><View class="w-px bg-border" /></If>
                    <Provider id={provider().id} name={provider().name} shortcut={provider().shortcut}
                      usage={provider().usage} compact={card().span < 6} open={() => press(provider().id)} />
                  </>}</Each>
                </View>
              </If>
            </If>
            <If when={p.visible && card().id !== playerId && card().id !== limitsId && card().id !== powerId}>
              <ExtensionSurface command={`launcher:${card().id}`} activation={activations()[card().index] ?? 0} class="flex-1" />
            </If>
          </View>
        )}</Each>
      </View>
    )}</Each>
  </View>;
}
