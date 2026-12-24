import { Canvas, Image, Scroll, Text, View, computed, effect, keymap, resource, signal, token, type Resource } from "nsh";
import { Button, Tooltip } from "nsh/base";
import { Bip, ExtensionSurface } from "bip-native";
import type { CardAction } from "../state/cards";
import { resetTime, usageProviders, type Limit } from "../state/limits";

type Track = { title: string; artist: string; app: string; playing: boolean; artwork?: string };
const limitsId = "ai-usage/limits";
const playerId = "now-playing";
const feedback = "hover:bg-keycap focus-visible:bg-accent active:bg-accent";

const glyphs = {
  limits: "M3 12h4v9H3zM10 3h4v18h-4zM17 8h4v13h-4z",
  music: "M8 5l12-3v14a4 3 0 1 1-2-2.6V7l-8 2v10a4 3 0 1 1-2-2.6z",
  previous: "M4 4h3v16H4zM20 4v16L7 12z",
  play: "M6 3v18l15-9z",
  pause: "M5 4h5v16H5zM14 4h5v16h-5z",
  next: "M17 4h3v16h-3zM4 4v16l13-8z",
};

function Glyph(p: { name: keyof typeof glyphs; size: number }) {
  const svg = () => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="${glyphs[p.name]}"/></svg>`;
  return <Image src={`data:image/svg+xml,${encodeURIComponent(svg())}`}
    style={{ width: p.size, height: p.size, tintColor: token(p.name === "limits" ? "primary" : "foreground") }} />;
}

function Ring(p: { limit: Limit }) {
  return <Canvas class="size-3.5" draw={(cx, { width }) => {
    const center = width / 2;
    const start = -Math.PI / 2;
    cx.lineWidth = 2.5;
    cx.strokeStyle = token("border");
    cx.beginPath();
    cx.arc(center, center, center - 1.5, 0, 2 * Math.PI);
    cx.stroke();
    if (p.limit.used > 0) {
      cx.strokeStyle = token(p.limit.used >= 80 ? "destructive" : "primary");
      cx.beginPath();
      cx.arc(center, center, center - 1.5, start, start + 2 * Math.PI * p.limit.used / 100);
      cx.stroke();
    }
  }} />;
}

function Provider(p: {
  id: string; name: string; shortcut: string; usage: Resource<Limit[]>; compact: boolean; open: () => void;
}) {
  const status = () => p.usage.loading() ? "Checking…" : p.usage()?.length ? "Refresh failed" : "Unavailable";
  return <View class="flex-1 min-w-0 overflow-hidden">
    <Button testID={`widget-${p.id}`} accessibilityLabel={`Open ${p.name} usage`} onPress={p.open}
      class={`h-6 flex-row items-center ${p.compact ? "justify-center" : "justify-between px-2"} ${feedback}`}>
      <Text class="text-[12px] font-semibold text-foreground">{p.name}</Text>
      <If when={!p.compact}><Text class="text-[11px] text-muted-foreground">{keymap.label(p.shortcut)}</Text></If>
    </Button>
    <If when={!p.usage.error() && p.usage()?.length} else={
      <Button testID={`widget-${p.id}-status`} accessibilityLabel={`${p.name}: ${status()}. Open usage`}
        onPress={p.open} class={`flex-1 items-center justify-center pb-1 ${feedback}`}>
        <Text class="line-clamp-1 text-[11px] text-muted-foreground">{status()}</Text>
      </Button>
    }>
      <Scroll horizontal scrollbar={false} keyboardShouldPersistTaps="always"
        testID={`widget-${p.id}-limits`} accessibilityLabel={`${p.name} limits`} class="flex-1" contentClass="flex-row grow">
        <Each of={p.usage()} key={limit => `${limit.name}:${limit.reset}`}>{limit => (
          <Button testID={`widget-${p.id}-${limit().name}`} onPress={p.open}
            accessibilityLabel={`${p.name} ${limit().name}: ${limit().used}% used, ${limit().reset ? "resets " : ""}${resetTime(limit().reset)}`}
            tooltip={<Tooltip><Text class="rounded-md bg-popover px-2 py-1 text-[12px] text-foreground">
              {limit().reset ? `Resets ${resetTime(limit().reset)}` : "Not started"}
            </Text></Tooltip>}
            class={`grow shrink-0 ${p.compact ? "min-w-[35px]" : "min-w-[70px]"} items-center justify-center gap-0.5 pb-1 ${feedback}`}>
            <View class="flex-row items-center gap-1">
              <Ring limit={limit()} />
              <Text class="text-[11px] font-medium text-foreground">{p.compact ? limit().name : `${limit().name} ${limit().used}%`}</Text>
            </View>
            <Text class="text-[10px] text-muted-foreground">{p.compact ? `${limit().used}%` : resetTime(limit().reset)}</Text>
          </Button>
        )}</Each>
      </Scroll>
    </If>
  </View>;
}

function Player(p: { track?: Track; status: string; compact: boolean; press: (action: string) => void }) {
  const title = () => p.track?.title || p.track?.app || "Now Playing";
  const detail = () => p.track ? p.track.artist || p.track.app : p.status;
  return <View class="flex-1">
    <Button onPress={() => p.press("open")} testID="widget-media-open"
      accessibilityLabel={p.track ? `Open ${p.track.app}: ${title()}, ${detail()}` : `${p.status}. Refresh Now Playing`}
      class={`flex-1 flex-row items-center gap-2.5 px-2.5 ${feedback}`}
      classList={{ "pr-[92px]": !!p.track && !p.compact, "pb-6": !!p.track && p.compact }}>
      <View class={`rounded-lg overflow-hidden bg-keycap items-center justify-center ${p.compact ? "size-7" : "size-10"}`}>
        <If when={p.track?.artwork} else={<Glyph name="music" size={18} />}>
          {src => <Image src={src()} class="size-full" />}
        </If>
      </View>
      <View class="flex-1 min-w-0">
        <Text class={`line-clamp-1 font-medium text-foreground ${p.compact ? "text-[12px]" : "text-[14px]"}`}>{title()}</Text>
        <Text class={`line-clamp-1 text-muted-foreground ${p.compact ? "text-[11px]" : "text-[12px]"}`}>{detail()}</Text>
      </View>
    </Button>
    <If when={p.track}>{track => (
      <View class={p.compact ? "absolute bottom-0 inset-x-0 flex-row justify-center" : "absolute right-1 inset-y-0 flex-row items-center"}
        style={{ pointerEvents: "box-none" }}>
        <Each of={["previous", track().playing ? "pause" : "play", "next"] as const}>{action => (
          <Button testID={`widget-media-${action()}`} onPress={() => p.press(action())}
            accessibilityLabel={action()[0].toUpperCase() + action().slice(1)}
            class={`w-7 items-center justify-center rounded-lg ${p.compact ? "h-6" : "h-7"} ${feedback}`}>
            <Glyph name={action()} size={18} />
          </Button>
        )}</Each>
      </View>
    )}</If>
  </View>;
}

function reading<T>(visible: () => boolean, interval: number, load: () => Promise<T>): Resource<T> {
  const value = resource<boolean, T>(visible, load);
  effect(() => {
    if (!visible()) return;
    const timer = setInterval(() => { if (!value.loading()) value.refetch(); }, interval);
    return () => clearInterval(timer);
  });
  return value;
}

async function nowPlaying(): Promise<Track | null> {
  try {
    return await Bip.widget("media") as Track;
  } catch (e) {
    // Keep the idle label stable while polling, just like an active track.
    if (String(e).includes("No current player")) return null;
    throw e;
  }
}

export function Widgets(p: {
  rows: string[][]; visible: boolean; active: boolean; selected: number; select: (index: number) => void;
  onReady: (controls: (id: string) => CardAction[]) => void;
  settings: () => void; error: (message: string) => void; hide: () => void; connect: boolean;
}) {
  // Selection is row-major. Vertical moves follow the center of the card, not its ordinal.
  const grid = computed(() => {
    let index = 0;
    return p.rows.map((row, y) => {
      let end = 0;
      return row.map(spec => {
        const split = spec.lastIndexOf(":");
        const span = Number(spec.slice(split + 1));
        end += span;
        return { id: spec.slice(0, split), span, end, y, index: index++ };
      });
    });
  });
  const cards = computed(() => grid().flat());
  const selected = computed(() => cards()[p.selected]);
  const hasLimits = computed(() => p.visible && cards().some(c => c.id === limitsId));
  const hasPlayer = computed(() => p.visible && cards().some(c => c.id === playerId));
  const media = reading(hasPlayer, 3000, nowPlaying);
  const track = () => media.error() ? undefined : media() ?? undefined;
  const status = () => media.error() ? "Unavailable" : media() === null ? "Nothing playing" : "Checking…";
  const providers = usageProviders.map(provider => ({
    ...provider,
    usage: reading(() => hasLimits() && p.connect, 180000, () => Bip.widget(provider.id) as Promise<Limit[]>),
  }));

  let running = false;
  let session = 0;
  effect(() => {
    if (p.active) return () => { session++; running = false; };
  });

  async function press(action: string) {
    if (!p.active || running) return;
    const provider = providers.some(provider => provider.id === action);
    if (action === "settings" || (provider && !p.connect)) return p.settings();
    if (!provider && !track()) {
      if (!media.loading()) media.refetch();
      return;
    }
    const started = session;
    running = true;
    try {
      if (provider) await Bip.provider(action);
      else await Bip.media(action);
      if (started !== session) return;
      if (provider || action === "open") p.hide();
      else if (hasPlayer()) media.refetch();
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
      const next = grid()[card.y + dy]?.find(c => c.end >= card.end - card.span / 2);
      p.select(next?.index ?? -1);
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
    if (id === playerId || id === limitsId) return press(id === playerId ? "open" : providers[0].id);
    const index = p.selected;
    activations.update(all => ({ ...all, [index]: (all[index] ?? 0) + 1 }));
  }
  p.onReady(id => {
    const primary = (label: string): CardAction => ({ id: "open", label, shortcut: "enter", run: () => open(id) });
    if (id === limitsId) {
      if (!p.connect) return [primary("Set Up AI Limits")];
      return providers.map(({ id, name, shortcut }, i) => i === 0 ? primary(`Open ${name} Usage`) :
        { id: "globe", label: `Open ${name} Usage`, shortcut, run: () => press(id) });
    }
    if (id !== playerId) return [primary("Open Widget")];
    const current = track();
    if (!current) return [primary("Refresh Now Playing")];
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
    // Command keeps the input focus and binds these same keys for its results.
    keymap.bind({ left: () => move(-1, 0), right: () => move(1, 0), up: () => move(0, -1), down: () => move(0, 1) },
      { when: "always", overFocused: true, repeat: true });
    keymap.bind("enter", () => {
      const id = selected()?.id;
      if (id) open(id);
    }, { when: "always", overFocused: true });
  });

  return <View class="px-[9px] pt-2 gap-2">
    <Each of={grid()}>{row => (
      <View class="h-16 flex-row gap-2">
        <Each of={row()}>{card => (
          <View style={{ flex: card().span }} testID={`widget-${card().id}`}
            accessibilityState={{ selected: p.selected === card().index }}
            class="min-w-0 overflow-hidden rounded-xl border border-border bg-veil selected:bg-accent selected:border-primary">
            <If when={card().id === playerId}>
              <Player track={track()} status={status()} compact={card().span < 6} press={press} />
            </If>
            <If when={card().id === limitsId}>
              <If when={p.connect} else={
                <Button testID="widget-enable-limits" accessibilityLabel="Enable AI limits in Settings"
                  class={`flex-1 flex-row items-center gap-2.5 px-2.5 ${feedback}`} onPress={() => press("settings")}>
                  <If when={card().span >= 6}>
                    <View class="size-10 items-center justify-center rounded-lg bg-accent"><Glyph name="limits" size={20} /></View>
                  </If>
                  <View class="flex-1">
                    <Text class="text-[14px] font-medium text-foreground">AI limits</Text>
                    <If when={card().span >= 6} else={<Text class="text-[12px] text-primary">Enable in Settings</Text>}>
                      <Text class="text-[12px] text-muted-foreground">Codex and Antigravity</Text>
                    </If>
                  </View>
                  <If when={card().span >= 6}><Text class="text-[12px] font-medium text-primary">Enable…</Text></If>
                </Button>
              }>
                <View class="flex-1 flex-row">
                  <Each of={providers}>{(provider, i) => <>
                    <If when={i() > 0}><View class="w-px my-2 bg-border" /></If>
                    <Provider id={provider().id} name={provider().name} shortcut={provider().shortcut}
                      usage={provider().usage} compact={card().span < 6} open={() => press(provider().id)} />
                  </>}</Each>
                </View>
              </If>
            </If>
            <If when={p.visible && card().id !== playerId && card().id !== limitsId}>
              <ExtensionSurface command={`launcher:${card().id}`} activation={activations()[card().index] ?? 0} class="flex-1" />
            </If>
          </View>
        )}</Each>
      </View>
    )}</Each>
  </View>;
}
