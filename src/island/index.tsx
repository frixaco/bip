import { Text, View, cleanup, computed, effect, reduceMotion, resource, signal, type ViewRef } from "nsh";
import { Button } from "nsh/base";
import { Window, displays, type Display } from "nsh/desktop";
import { Bip } from "bip-native";
import { usageProviders, type Limit } from "../state/limits";
import { poll, useLimits, useMedia } from "../state/media";
import { power } from "../state/power";
import { profile } from "../state/profile";
import { Expanded, activityStatus, label, type Activity, type Provider } from "./Expanded";

type Context = { hidden: boolean; playerFront: boolean; haptics: boolean; limitWarning: number };
const frame = { width: 432, height: 320 };
const usageEnabled = () => profile()?.values.launcher?.usage === true;

const notice = signal<string[]>();
let clearNotice: number | undefined;

export function announce(title: string, detail: string) {
  if (!profile()?.values.island?.enabled) return;
  notice.set([title, detail]);
  clearTimeout(clearNotice);
  clearNotice = setTimeout(() => notice.set(undefined), 1400);
}

function provider(id: string, name: string): Provider {
  const enabled = computed(usageEnabled);
  const limits = useLimits(id, enabled);
  const reset = signal(false);
  let previous: Limit[] = [];
  effect(() => {
    reset.set(false);
    if (!enabled()) { previous = []; return; }
    if (limits.state() !== "ready") return;
    const current = limits() ?? [];
    // Don't announce a reset from a clock alone: wait for a new window from the provider.
    const changed = previous.some(({ name, reset }) => reset !== null && reset * 1000 <= Date.now() &&
      current.some(next => next.name === name && (next.reset === null || next.reset > reset)));
    previous = current;
    if (!changed) return;
    reset.set(true);
    const timer = setTimeout(() => reset.set(false), 5000);
    return () => clearTimeout(timer);
  });
  return { id, name, limits, reset };
}

export function Island(p: { revision: number; openOn: string; settings: () => void }) {
  const screen = computed(() => displays().find(d => d.cutouts.length) ?? displays().find(d => d.primary) ?? displays()[0]);
  const context = resource(screen, async display => {
    const { origin, size } = display.bounds;
    const bounds = [origin.x, origin.y, size.width, size.height];
    const state = await Bip.request({ method: "island.context", bounds }) as Context | null;
    return state && { ...state, display: display.id };
  });
  // A null response means there is no interactive session. Never mount the
  // live providers or request haptics in a headless host. While a game covers
  // this display only the coverage check remains active.
  poll(context, 1000, () => !!screen() && context() !== null);
  const show = computed(() => !context.error() && context()?.display === screen()?.id && context()?.hidden === false);
  return <If when={show()}>
    <Surface screen={screen()} context={context()!} revision={p.revision} openOn={p.openOn} settings={p.settings} />
  </If>;
}

function Surface(p: { screen: Display; context: Context; revision: number; openOn: string; settings: () => void }) {
  const notch = computed(() => p.screen.cutouts[0]);
  const origin = computed(() => {
    const anchor = notch() ?? p.screen.bounds;
    return { x: anchor.origin.x + (anchor.size.width - frame.width) / 2, y: anchor.origin.y };
  });
  effect(() => { Window.get("island")?.setBounds({ origin: origin() }); });

  const expanded = signal(false);
  const message = signal("");
  const items = resource(() => p.revision, () => Bip.request({ method: "island.list" }) as Promise<Activity[]>);
  poll(items, 500, () => !!items()?.some(item => item.finished || item.when));
  const media = useMedia();
  const track = () => media.error() ? undefined : media() ?? undefined;
  const sources = usageProviders.map(({ id, name }) => provider(id, name));
  const providers = computed(() => usageEnabled() ? sources : []);
  const summary = computed(() => {
    if (notice()) return notice();
    const rows = items() ?? [];
    const working = rows.filter(item => item.agent === "working");
    const slots = rows.filter(item => item.agent !== "working" || item === working[0]).slice(0, 2).map(item => {
      if (item.agent === "working") {
        const count = `${working.length} working`;
        return { title: "Amp", detail: count, brief: count };
      }
      const detail = item.agent === "waiting" ? "Approval" : activityStatus(item);
      const brief = item.agent || item.progress !== null ? `${detail}: ${item.title}` : item.title;
      return { title: item.title, detail, brief };
    });
    if (slots.length < 2 && power().active) {
      const { lid, label: powerLabel, remaining, paused } = power();
      const title = lid ? "Awake · Lid OK" : "Keep Awake";
      const brief = paused ? "Paused" : remaining === null ? title : `${lid ? "Lid OK" : "Awake"} ${powerLabel}`;
      slots.push({ title, detail: powerLabel, brief });
    }
    for (const entry of providers()) {
      if (entry.limits.error()) continue;
      const used = Math.max(...(entry.limits() ?? []).filter(l => l.reset && l.reset * 1000 > Date.now()).map(l => l.used));
      if (entry.reset() || used >= p.context.limitWarning) {
        const detail = entry.reset() ? "Reset" : `${used}%`;
        slots.push({ title: entry.name, detail, brief: `${entry.name} ${detail}` });
      }
    }
    const song = track();
    if (song && (song.playing || p.context.playerFront)) {
      const title = song.title || song.app;
      const slot = { title, detail: song.playing ? song.artist || song.app : "Paused", brief: title };
      if (p.context.playerFront) slots.splice(rows.filter(item => item.agent === "waiting").length, 0, slot);
      else slots.push(slot);
    }
    const [first, second] = slots;
    return first && (second ? [first.brief, second.brief] : [first.title, first.detail]);
  });
  const visible = () => !!notch() || expanded() || !!summary();

  let shape: ViewRef | undefined;
  const delays: number[] = [];
  let disposed = false;
  function cancel() { delays.splice(0).forEach(clearTimeout); }
  cleanup(() => { disposed = true; cancel(); });
  function tick(opening: boolean) {
    if (p.context.haptics && visible() && (opening || p.openOn !== "click")) {
      void Bip.request({ method: "island.haptic", opening }).catch(e => { if (!disposed) message.set(String(e)); });
    }
  }
  function resize(open: boolean) {
    cancel();
    if (expanded() === open) return;
    if (open) tick(true);
    if (!reduceMotion()) shape?.animateLayout({ type: "bezier", bezier: [0.2, 0, 0, 1], duration: 200 });
    expanded.set(open);
    message.set("");
  }
  function hover(inside: boolean) {
    cancel();
    if (p.openOn !== "click" && inside !== expanded()) {
      if (inside && p.context.haptics) {
        for (const ms of [80, 150, 205]) delays.push(setTimeout(() => tick(false), ms));
      }
      delays.push(setTimeout(() => {
        if (p.openOn !== "click" && visible()) resize(inside);
      }, inside ? 250 : 200));
    }
  }
  function open() {
    resize(true);
    Window.get("island")?.focus();
  }
  function perform(action: Promise<unknown>) {
    message.set("");
    action.catch(e => { if (!disposed) message.set(String(e)); });
  }
  function control(action: string) {
    perform(Bip.media(action).then(() => {
      if (!disposed && action !== "open") media.refetch();
    }));
  }

  return <Window id="island" title="Dynamic Island" kind="popup" transparent shadow={false} activate={false} focusable
    level="aboveDock" workspaces="all" pointerEvents="box-none" defaultSize={frame} defaultPosition={origin()}
    open={visible()} closeOnBlur={false} closeOnEscape={false} closeOnPress={false}
    onClosePress={() => resize(false)} onFocusChange={({ focused }) => { if (!focused) resize(false); }}>
    <View class="flex-1 items-center" style={{ pointerEvents: "box-none" }}>
      <View ref={ref => shape = ref} testID="island-surface" accessibilityLabel="Dynamic Island, drop files here"
        class={expanded() || !notch() ? `overflow-hidden bg-blackout ${notch() ? "rounded-b-[20px]" : "rounded-[20px]"}` : ""}
        style={expanded() ? frame : notch()?.size ?? { width: 48, height: 8 }}
        onMouseEnter={() => hover(true)} onMouseLeave={() => hover(false)}
        onFileDrop={({ uris }) => { open(); perform(Bip.request({ method: "shelf.add", uris })); }}>
        <If when={expanded()} else={
          <Button testID="island-open" accessibilityLabel="Open Dynamic Island" accessibilityHint={summary()?.join(", ")}
            class="flex-1" onPress={open} />
        }>
          <View class="flex-row items-center justify-center" style={{ height: notch()?.size.height ?? 28 }}>
            <If when={notice()}>{slots => <>
              <Text class={`flex-1 text-center ${label}`}>{slots()[0]}</Text>
              <View style={{ width: notch()?.size.width ?? 0 }} />
              <Text class={`flex-1 text-center ${label}`}>{slots()[1]}</Text>
            </>}</If>
          </View>
          <Expanded revision={p.revision} items={items() ?? []} message={String(message() || items.error() || media.error() || "")}
            usageEnabled={usageEnabled} track={track()} media={control} providers={providers()}
            close={() => resize(false)} settings={p.settings} perform={perform} />
        </If>
      </View>
    </View>
  </Window>;
}
