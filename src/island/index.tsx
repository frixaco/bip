import { Text, View, cleanup, computed, effect, reduceMotion, resource, signal } from "nsh";
import { Button } from "nsh/base";
import { Window, displays, type Display } from "nsh/desktop";
import { Bip } from "bip-native";
import { usageProviders, type Limit } from "../state/limits";
import { poll, useLimits } from "../state/media";
import { power } from "../state/power";
import { profile } from "../state/profile";
import { Icon, type IconName } from "../ui";
import { islandWidth, radius } from "../ui/tokens";
import { DEFAULT_MODULES, Expanded, activityStatus, type Activity, type Provider } from "./Expanded";

type Context = {
  hidden: boolean;
  playerFront: boolean;
  haptics: boolean;
  limitWarning: number;
  modules?: string[];
  showAwake?: boolean;
  showAiLimits?: boolean;
  showServers?: boolean;
  showShelf?: boolean;
  showMediaHud?: boolean;
};

type Notice = { title: string; detail: string };
type ParsedHud =
  | { kind: "level"; icon: IconName; percent: number; value: string; label: string }
  | { kind: "notice"; icon: IconName; title: string; detail: string; label: string };

const frame = { width: islandWidth, height: 412 };
const usageEnabled = () => profile()?.values.launcher?.usage === true;

const notice = signal<Notice>();
let clearNotice: number | undefined;

export function announce(title: string, detail: string) {
  if (!profile()?.values.island?.enabled) return;
  notice.set({ title, detail });
  clearTimeout(clearNotice);
  clearNotice = setTimeout(() => notice.set(undefined), 1400);
}

export function parseHud(title: string, detail: string): ParsedHud {
  if (title === "Volume") {
    const muted = detail.trim().toLowerCase() === "muted";
    const parsed = muted ? 0 : Number.parseFloat(detail);
    const percent = Number.isFinite(parsed) ? Math.max(0, Math.min(100, parsed)) : 0;
    return {
      kind: "level",
      icon: muted ? "volume-mute" : "volume",
      percent,
      value: muted ? "Muted" : detail,
      label: `Volume ${muted ? "Muted" : detail}`,
    };
  }
  if (title === "Brightness") {
    const parsed = Number.parseFloat(detail);
    const percent = Number.isFinite(parsed) ? Math.max(0, Math.min(100, parsed)) : 0;
    return {
      kind: "level",
      icon: "sun",
      percent,
      value: detail,
      label: `Brightness ${detail}`,
    };
  }
  const cleanDetail = detail === "✓" ? "" : detail;
  return {
    kind: "notice",
    icon: "check",
    title,
    detail: cleanDetail,
    label: cleanDetail ? `${title} ${cleanDetail}` : title,
  };
}

export function resolveHud(current: Notice | undefined, showMediaHud: boolean): ParsedHud | undefined {
  if (!current) return undefined;
  const isMedia = current.title === "Volume" || current.title === "Brightness";
  if (isMedia && !showMediaHud) return undefined;
  return parseHud(current.title, current.detail);
}

function HudBar(p: { hud: ParsedHud }) {
  if (p.hud.kind === "level") {
    return (
      <View
        testID="island-hud"
        accessibilityLabel={p.hud.label}
        class="flex-1 flex-row items-center gap-2.5 px-3.5"
      >
        <Icon name={p.hud.icon} size={15} tone="on-blackout" testID={`island-hud-icon-${p.hud.icon}`} />
        <View testID="island-hud-track" class="flex-1 h-1.5 rounded-full bg-island-tile overflow-hidden">
          <View
            testID="island-hud-fill"
            class="h-full rounded-full bg-on-blackout"
            style={{ width: `${p.hud.percent}%` }}
          />
        </View>
        <Text testID="island-hud-value" class="text-[12px] font-medium text-on-blackout/75 tabular-nums">
          {p.hud.value}
        </Text>
      </View>
    );
  }
  return (
    <View
      testID="island-hud"
      accessibilityLabel={p.hud.label}
      class="flex-1 flex-row items-center justify-center gap-1.5 px-3.5"
    >
      <Icon name={p.hud.icon} size={14} tone="primary" testID="island-hud-icon-check" />
      <Text class="text-[12px] font-medium text-on-blackout line-clamp-1">{p.hud.title}</Text>
      <If when={p.hud.detail}>
        {text => <Text class="text-[12px] text-on-blackout/65 tabular-nums line-clamp-1">{text()}</Text>}
      </If>
    </View>
  );
}

function provider(id: string, name: string, allow: () => boolean): Provider {
  const enabled = computed(() => usageEnabled() && allow());
  const limits = useLimits(id, enabled);
  const reset = signal(false);
  let previous: Limit[] = [];
  let resetActive = false;
  let generation = 0;
  let disposed = false;
  cleanup(() => { disposed = true; generation++; });
  function setResetDeferred(value: boolean, gen: number) {
    queueMicrotask(() => {
      if (!disposed && gen === generation) reset.set(value);
    });
  }
  effect(() => {
    const gen = ++generation;
    if (resetActive) {
      resetActive = false;
      setResetDeferred(false, gen);
    }
    if (!enabled()) { previous = []; return; }
    if (limits.state() !== "ready") return;
    const current = limits() ?? [];
    // Don't announce a reset from a clock alone: wait for a new window from the provider.
    const changed = previous.some(
      ({ name, reset }) =>
        reset !== null &&
        reset * 1000 <= Date.now() &&
        current.some(next => next.name === name && (next.reset === null || next.reset > reset)),
    );
    previous = current;
    if (!changed) return;
    resetActive = true;
    setResetDeferred(true, gen);
    const timer = setTimeout(() => {
      if (disposed || gen !== generation) return;
      resetActive = false;
      reset.set(false);
    }, 5000);
    return () => clearTimeout(timer);
  });
  return { id, name, limits, reset };
}

export function Island(p: { revision: number; openOn: string; settings: () => void }) {
  const screen = computed(() => displays().find(d => d.cutouts.length) ?? displays().find(d => d.primary) ?? displays()[0]);
  const context = resource(screen, async display => {
    const { origin, size } = display.bounds;
    const bounds = [origin.x, origin.y, size.width, size.height];
    const state = (await Bip.request({ method: "island.context", bounds })) as Context | null;
    return state && { ...state, display: display.id };
  });
  // A null response means there is no interactive session. Never mount the
  // live providers or request haptics in a headless host. While a game covers
  // this display only the coverage check remains active.
  poll(context, 1000, () => !!screen() && context() !== null);
  const show = computed(() => !context.error() && context()?.display === screen()?.id && context()?.hidden === false);
  return (
    <If when={show()}>
      <Surface screen={screen()} context={context()!} revision={p.revision} openOn={p.openOn} settings={p.settings} />
    </If>
  );
}

function Surface(p: { screen: Display; context: Context; revision: number; openOn: string; settings: () => void }) {
  const notch = computed(() => p.screen.cutouts[0]);
  const origin = computed(() => {
    const anchor = notch() ?? p.screen.bounds;
    return { x: anchor.origin.x + (anchor.size.width - frame.width) / 2, y: anchor.origin.y };
  });
  effect(() => { Window.get("island")?.setBounds({ origin: origin() }); });

  const expanded = signal(false);
  const dragOver = signal(false);
  const dragCount = signal(0);
  const message = signal("");

  const showAiLimits = () => p.context.showAiLimits !== false;
  const showAwake = () => p.context.showAwake !== false;
  const showMediaHud = () => p.context.showMediaHud !== false;

  const items = resource(() => p.revision, () => Bip.request({ method: "island.list" }) as Promise<Activity[]>);
  poll(items, 500, () => !!items()?.some(item => item.finished || item.when));

  const sources = usageProviders.map(({ id, name }) => provider(id, name, showAiLimits));
  const providers = computed(() => (usageEnabled() && showAiLimits() ? sources : []));

  const activeHud = computed<ParsedHud | undefined>(() => resolveHud(notice(), showMediaHud()));

  const summary = computed(() => {
    const hud = activeHud();
    if (hud) return [hud.label];
    const rows = (items() ?? []).filter(item => !item.agent);
    const slots = rows.slice(0, 2).map(item => {
      const detail = activityStatus(item);
      const brief = item.progress !== null ? `${detail}: ${item.title}` : item.title;
      return { title: item.title, detail, brief };
    });
    if (slots.length < 2 && showAwake() && power().active) {
      const { label: powerLabel, paused } = power();
      const brief = paused ? "Awake · Paused" : `Awake · ${powerLabel}`;
      slots.push({ title: "Awake", detail: powerLabel, brief });
    }
    for (const entry of providers()) {
      if (entry.limits.error()) continue;
      const used = Math.max(
        ...(entry.limits() ?? []).filter(l => l.reset && l.reset * 1000 > Date.now()).map(l => l.used),
      );
      if (entry.reset() || used >= p.context.limitWarning) {
        const remaining = Math.max(0, Math.min(100, Math.round(100 - used)));
        const detail = entry.reset() ? "Reset" : `${remaining}%`;
        slots.push({ title: entry.name, detail, brief: `${entry.name} ${detail}` });
      }
    }
    const [first, second] = slots;
    return first && (second ? [first.brief, second.brief] : [first.title, first.detail]);
  });

  const visible = () => !!notch() || expanded() || dragOver() || !!activeHud() || !!summary();
  const motionClass = () => (reduceMotion() ? "" : "transition-all duration-150");
  const dropLabel = () => {
    const count = dragCount();
    if (count <= 0) return "Drop to shelf";
    return `Drop ${count} ${count === 1 ? "file" : "files"} to shelf`;
  };

  const delays: number[] = [];
  let disposed = false;
  function cancel() { delays.splice(0).forEach(clearTimeout); }
  cleanup(() => { disposed = true; cancel(); });

  function tick(opening: boolean) {
    if (p.context.haptics && visible() && (opening || p.openOn !== "click")) {
      void Bip.request({ method: "island.haptic", opening }).catch(e => {
        if (!disposed) message.set(String(e));
      });
    }
  }
  function resize(open: boolean) {
    cancel();
    if (!open) leaveDrag();
    if (expanded() === open) return;
    if (open) tick(true);
    expanded.set(open);
    message.set("");
  }
  function hover(inside: boolean) {
    cancel();
    if (p.openOn !== "click" && inside !== expanded()) {
      if (inside && p.context.haptics) {
        for (const ms of [80, 150, 205]) delays.push(setTimeout(() => tick(false), ms));
      }
      delays.push(
        setTimeout(() => {
          if (p.openOn !== "click" && visible()) resize(inside);
        }, inside ? 250 : 200),
      );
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
  function enterDrag(count: number) {
    cancel();
    dragOver.set(true);
    dragCount.set(count);
  }
  function leaveDrag() {
    dragOver.set(false);
    dragCount.set(0);
  }

  const surfaceStyle = computed(() => {
    const n = notch();
    if (expanded()) {
      return {
        width: islandWidth,
        maxHeight: frame.height,
        borderBottomLeftRadius: radius.island,
        borderBottomRightRadius: radius.island,
      };
    }
    if (dragOver()) {
      return {
        width: Math.max(244, (n?.size.width ?? 0) + 64),
        height: n ? n.size.height + 38 : 40,
        borderBottomLeftRadius: 20,
        borderBottomRightRadius: 20,
      };
    }
    if (activeHud()) {
      return {
        width: Math.max(268, (n?.size.width ?? 0) + 96),
        height: n ? n.size.height + 34 : 36,
        borderBottomLeftRadius: 18,
        borderBottomRightRadius: 18,
      };
    }
    if (n) {
      return {
        width: n.size.width,
        height: n.size.height,
        borderBottomLeftRadius: 16,
        borderBottomRightRadius: 16,
      };
    }
    return {
      width: 72,
      height: 10,
      borderBottomLeftRadius: 10,
      borderBottomRightRadius: 10,
    };
  });

  const surfaceClass = computed(() => {
    const motion = motionClass();
    if (expanded()) {
      return `overflow-hidden bg-blackout text-on-blackout border-x border-b ${
        dragOver() ? "border-primary" : "border-island-border"
      } ${motion}`;
    }
    if (dragOver()) {
      return `overflow-hidden bg-blackout text-on-blackout border-x border-b border-primary ${motion}`;
    }
    if (activeHud() || !notch()) {
      return `overflow-hidden bg-blackout text-on-blackout border-x border-b border-island-border ${motion}`;
    }
    return `overflow-hidden bg-blackout text-on-blackout ${motion}`;
  });

  return (
    <Window
      id="island"
      title="Dynamic Island"
      kind="popup"
      transparent
      shadow={false}
      activate={false}
      focusable
      level="aboveDock"
      workspaces="all"
      pointerEvents="box-none"
      defaultSize={frame}
      defaultPosition={origin()}
      open={visible()}
      closeOnBlur={false}
      closeOnEscape={false}
      closeOnPress={false}
      onClosePress={() => resize(false)}
      onFocusChange={({ focused }) => { if (!focused) resize(false); }}
    >
      <View class="flex-1 items-center" style={{ pointerEvents: "box-none" }}>
        <View
          testID="island-surface"
          accessibilityLabel="Dynamic Island, drop files here"
          class={surfaceClass()}
          style={surfaceStyle()}
          onMouseEnter={() => hover(true)}
          onMouseLeave={() => hover(false)}
          onFileDragEnter={e => {
            if (e.uris.length > 0 || e.links.length === 0) enterDrag(e.uris.length);
          }}
          onFileDragLeave={leaveDrag}
          onDragEnter={e => enterDrag(Array.isArray(e.value) ? e.value.length : 0)}
          onDragOver={e => { if (!dragOver()) enterDrag(Array.isArray(e.value) ? e.value.length : 0); }}
          onDragLeave={leaveDrag}
          onDrop={leaveDrag}
          onFileDrop={({ uris }) => {
            leaveDrag();
            if (!uris.length) return;
            open();
            perform(Bip.request({ method: "shelf.add", uris }));
          }}
        >
          <If
            when={expanded()}
            else={
              <If
                when={dragOver()}
                else={
                  <Button
                    testID="island-open"
                    accessibilityLabel={activeHud()?.label ?? "Open Dynamic Island"}
                    accessibilityHint={summary()?.join(", ")}
                    class="flex-1"
                    onPress={open}
                  >
                    <If when={activeHud()}>
                      {hud => (
                        <View class="flex-1">
                          <If when={notch()}>{n => <View style={{ height: n().size.height }} />}</If>
                          <HudBar hud={hud()} />
                        </View>
                      )}
                    </If>
                  </Button>
                }
              >
                <View
                  testID="island-drop-halo"
                  accessibilityLabel={dropLabel()}
                  class="flex-1 bg-primary-soft"
                >
                  <If when={notch()}>{n => <View style={{ height: n().size.height }} />}</If>
                  <View class="flex-1 flex-row items-center justify-center gap-2 px-4">
                    <Icon name="folder" size={14} tone="primary" />
                    <Text class="text-[12px] font-medium text-primary line-clamp-1">{dropLabel()}</Text>
                  </View>
                </View>
              </If>
            }
          >
            <Expanded
              revision={p.revision}
              items={items() ?? []}
              message={String(message() || items.error() || "")}
              usageEnabled={usageEnabled}
              providers={providers()}
              hud={
                <If when={activeHud()}>
                  {hud => (
                    <View
                      testID="island-expanded-hud"
                      class="h-9 rounded-[12px] bg-island-tile border border-island-border"
                    >
                      <HudBar hud={hud()} />
                    </View>
                  )}
                </If>
              }
              modules={p.context.modules ?? DEFAULT_MODULES}
              showAwake={showAwake()}
              showAiLimits={showAiLimits()}
              showServers={p.context.showServers !== false}
              showShelf={p.context.showShelf !== false}
              limitWarning={p.context.limitWarning}
              dragOver={dragOver()}
              notchWidth={notch()?.size.width ?? 0}
              topBarHeight={notch()?.size.height ?? 32}
              onCopyStack={count => announce("Copied", `${count} ${count === 1 ? "file" : "files"}`)}
              close={() => resize(false)}
              settings={p.settings}
              perform={perform}
            />
          </If>
        </View>
      </View>
    </Window>
  );
}
