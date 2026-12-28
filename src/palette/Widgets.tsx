import { Text, View, computed, effect, keymap, linkedSignal, signal } from "nsh";
import { Button } from "nsh/base";
import { Bip, Extensions, ExtensionSurface } from "bip-native";
import { columnAcross, type CardAction } from "../state/cards";
import { useMedia, type Track } from "../state/media";
import { activeAwakePreset, power, runPower } from "../state/power";
import { cardActions } from "../state/profile";
import { Chip, Icon, Toggle } from "../ui";
import { cardSurface } from "../ui/tokens";

const playerId = "now-playing";
const powerId = "keep-awake";

function triggerCardAction(widget: string, actionId: string) {
  const trigger = (Extensions as unknown as {
    triggerCardAction?: (widget: string, actionId: string) => Promise<void> | void;
  }).triggerCardAction;
  if (typeof trigger === "function") {
    void Promise.resolve(trigger(widget, actionId)).catch(() => {});
  }
}

const AWAKE_DURATIONS = [
  { value: "30m", label: "30m" },
  { value: "1h", label: "1h" },
  { value: "2h", label: "2h" },
  { value: "4h", label: "4h" },
  { value: "forever", label: "∞" },
] as const;

function KeepAwake(p: { toggle: () => void; start: (duration: string) => void; extend: () => void; compact: boolean }) {
  const chosenPreset = signal<string | null>(null);
  const active = () => power().active;
  const timed = () => active() && power().remaining !== null;
  const selectedPreset = computed(() => activeAwakePreset(power(), chosenPreset()));
  const detail = () => [power().label, active() && power().lid && "Lid may close", power().warning].filter(Boolean).join(" · ");
  return <View class={`flex-1 justify-between px-2.5 py-2 ${active() ? "bg-primary-soft" : ""}`}>
    <View class="flex-row items-center gap-1.5">
      <Icon name="coffee" size={14} tone={active() ? "primary" : "muted"} />
      <Text class="text-[12px] font-medium text-foreground">Keep Awake</Text>
      <Text
        testID="widget-keep-awake-label"
        accessibilityLabel={detail()}
        class={`flex-1 line-clamp-1 tabular-nums text-[11px] ${active() ? "text-primary font-medium" : "text-muted-foreground"}`}
      >
        {power().label}
      </Text>
      <Toggle
        id="widget-keep-awake-toggle"
        label="Keep Awake"
        checked={active()}
        set={() => { chosenPreset.set(null); p.toggle(); }}
      />
    </View>
    <View class="flex-row items-center gap-0.5">
      <Each of={p.compact ? AWAKE_DURATIONS.slice(0, 3) : AWAKE_DURATIONS}>
        {item => (
          <Chip
            id={`widget-keep-awake-${item().value}`}
            label={item().label}
            compact
            tone={selectedPreset() === item().value ? "primary" : "default"}
            press={() => { chosenPreset.set(item().value); p.start(item().value); }}
            accessibilityLabel={`Keep Awake for ${item().value === "forever" ? "indefinitely" : item().label}`}
          />
        )}
      </Each>
      <View class="flex-1" />
      <Chip
        id="widget-keep-awake-extend"
        label="+30m"
        compact
        tone={timed() ? "primary" : active() ? "default" : "muted"}
        disabled={!active()}
        press={() => { chosenPreset.set(null); p.extend(); }}
        accessibilityLabel={active() ? "Extend Keep Awake by 30 minutes" : "Extend Keep Awake by 30 minutes (start a session first)"}
      />
    </View>
  </View>;
}

function Player(p: { track?: Track; status: string; checking: boolean; toggling: boolean; press: (action: string) => void }) {
  const app = () => p.track?.app.trim();
  const title = () => p.track?.title.trim() || app() || "Now Playing";
  const detail = () => p.track ? p.track.artist.trim() || (app() && app() !== title() ? app() : p.track.playing ? "Playing" : "Paused") : p.status;
  const description = () => p.track ? `${title()}\n${detail()}` : p.checking ? p.status : `${p.status}. Refresh Now Playing`;
  return <View class="flex-1 flex-row items-center px-2">
    <Button onPress={() => p.press("open")} testID="widget-media-open" disabled={p.checking} busy={p.checking}
      accessibilityLabel={p.track ? `Open ${app() || "player"}: ${description()}` : description()}
      class="flex-1 min-w-0 justify-center px-1.5 h-full focus-visible:bg-accent rounded-[8px]">
      <Text class="line-clamp-1 text-[12px] font-medium text-foreground">{title()}</Text>
      <Text class="line-clamp-1 text-[11px] text-muted-foreground">{detail()}</Text>
    </Button>
    <If when={p.track}>{track => (
      <View class="flex-row items-center gap-1">
        <Each of={["previous", track().playing ? "pause" : "play", "next"] as const}>{action => (
          <Button testID={`widget-media-${action()}`} onPress={() => p.press(action())}
            disabled={p.toggling && (action() === "pause" || action() === "play")}
            accessibilityLabel={action()[0].toUpperCase() + action().slice(1)}
            class="size-6 rounded-[6px] items-center justify-center border border-border bg-secondary hover:bg-accent disabled:opacity-50 focus-visible:bg-accent">
            <Icon
              name={action() === "previous" ? "arrow-left" : action() === "next" ? "chevron-right" : action() === "pause" ? "stop" : "play"}
              size={11}
              tone="foreground"
            />
          </Button>
        )}</Each>
      </View>
    )}</If>
  </View>;
}

export function Widgets(p: {
  rows: string[][]; visible: boolean; active: boolean; selected: number; select: (index: number) => void;
  onReady: (controls: (id: string) => CardAction[]) => void;
  settings: () => void; error: (message: string) => void;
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
  const hasPlayer = computed(() => p.visible && cards().some(c => c.id === playerId));
  const media = useMedia(hasPlayer);
  const track = () => media.error() ? undefined : media() ?? undefined;
  const checking = () => !track() && media() !== null && media.loading();
  const status = () => checking() ? "Checking…" : media.error() ? "Unavailable" : "Nothing playing";
  const toggling = linkedSignal(() => { track(); return false; });

  let running = false;
  let session = 0;
  effect(() => {
    if (p.active) return () => { session++; running = false; };
  });

  async function press(action: string, value?: string) {
    if (!p.active || running) return;
    const toggle = action === "play" || action === "pause";
    if (toggle && toggling()) return;
    if (action === "settings") return p.settings();
    const started = session;
    running = true;
    try {
      if (action === "toggle" || action === "start" || action === "extend") {
        p.error("");
        await runPower(action, value);
        return;
      }
      if (!track()) {
        if (!media.loading()) media.refetch();
        return;
      }
      await Bip.media(action);
      if (started !== session) return;
      if (action !== "open" && hasPlayer()) {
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
      p.select(grid()[y]?.[columnAcross(p.rows[card.y], card.x, p.rows[y])]?.index ?? -1);
    }
  }

  effect(() => {
    if (!p.active || !p.visible) return;
    const allActions = cardActions();
    const selId = selected()?.id;
    const bound = new Set<string>();
    for (const card of cards()) {
      if (card.id === powerId || card.id === playerId) continue;
      const list = allActions[card.id] ?? [];
      for (let i = 0; i < list.length; i++) {
        const act = list[i];
        if (!act.shortcut || bound.has(act.shortcut)) continue;
        // When this card is selected, Search.tsx binds shortcuts for actions after index 0.
        if (selId === card.id && i > 0) continue;
        bound.add(act.shortcut);
        const widgetId = card.id;
        const actionId = act.id;
        keymap.bind(act.shortcut, () => triggerCardAction(widgetId, actionId), { when: "always" });
      }
    }
  });
  const activations = signal<Record<number, number>>({});
  function open(id: string) {
    if (id === powerId) return press("toggle");
    if (id === playerId) return press("open");
    const extActions = cardActions()[id] ?? [];
    if (extActions.length > 0) {
      triggerCardAction(id, extActions[0].id);
      return;
    }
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
    if (id !== playerId) {
      const extActions = cardActions()[id] ?? [];
      if (extActions.length > 0) {
        return extActions.map((a, i) => ({
          id: a.id,
          label: a.label,
          shortcut: i === 0 ? "enter" : a.shortcut,
          run: () => triggerCardAction(id, a.id),
        }));
      }
      return [primary("Open Widget")];
    }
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

  return <View class="px-3 pt-2.5 gap-2">
    <Each of={grid()}>{row => {
      const remainder = () => Math.max(0, 12 - row().reduce((sum, card) => sum + card.span, 0));
      return (
        <View class="h-[76px] flex-row gap-2">
          <Each of={row()}>{card => {
            const isAwakeActive = () => card().id === powerId && power().active;
            return <View style={{ flex: card().span }} testID={`widget-${card().id}`}
              role="region"
              accessibilityLabel={card().id === powerId ? "Keep Awake widget" : card().id === playerId ? "Now Playing widget" : `${card().id} widget`}
              accessibilityState={{ selected: p.selected === card().index }}
              class={`min-w-0 overflow-hidden ${cardSurface} ${isAwakeActive() ? "border-primary-border" : ""} selected:bg-accent selected:border-primary`}>
              <If when={card().id === powerId}>
                <KeepAwake
                  compact={card().span < 4}
                  toggle={() => { p.select(card().index); void open(powerId); }}
                  start={duration => { p.select(card().index); void press("start", duration); }}
                  extend={() => {
                    if (!power().active) return;
                    p.select(card().index);
                    void press("extend", "30m");
                  }}
                />
              </If>
              <If when={card().id === playerId}>
                <Player track={track()} status={status()} checking={checking()} toggling={toggling()}
                  press={action => { p.select(card().index); void press(action); }} />
              </If>
              <If when={card().id !== playerId && card().id !== powerId}>
                <ExtensionSurface command={`launcher:${card().id}`} activation={activations()[card().index] ?? 0} class="flex-1" />
              </If>
            </View>;
          }}</Each>
          <If when={remainder() > 0}>
            <View style={{ flex: remainder() }} />
          </If>
        </View>
      );
    }}</Each>
  </View>;
}
