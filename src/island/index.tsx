import { Easing, Text, View, cleanup, computed, createAnimatedValue, effect, reduceMotion, resource, signal, type ViewRef } from "nsh";
import { Button } from "nsh/base";
import { Window, displays, type Display } from "nsh/desktop";
import { Bip } from "bip-native";
import { poll } from "../state/media";
import { power } from "../state/power";
import { profile } from "../state/profile";
import { Icon, type IconName } from "../ui";
import { islandGlass } from "../ui/glass";
import { islandWidth, radius } from "../ui/tokens";
import { DEFAULT_MODULES, Expanded, activityStatus, type Activity } from "./Expanded";

type Context = {
  hidden: boolean;
  playerFront: boolean;
  haptics: boolean;
  modules?: string[];
  showAwake?: boolean;
  showServers?: boolean;
  showShelf?: boolean;
  showMediaHud?: boolean;
};

type Notice = { title: string; detail: string };
type ParsedHud =
  | { kind: "level"; icon: IconName; percent: number; value: string; label: string }
  | { kind: "notice"; icon: IconName; title: string; detail: string; label: string };

const frame = { width: islandWidth, height: 412 };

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
        <View testID="island-hud-track" class="flex-1 h-1.5 rounded-full bg-on-blackout/25 overflow-hidden">
          <View
            testID="island-hud-fill"
            class="h-full rounded-full bg-on-blackout"
            style={{ width: `${p.hud.percent}%` }}
          />
        </View>
        <Text testID="island-hud-value" class="min-w-10 text-right text-[12px] font-medium text-on-blackout/85 tabular-nums">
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
      <Icon name={p.hud.icon} size={14} tone="on-blackout" testID="island-hud-icon-check" accessibilityLabel="Notice checkmark" />
      <Text class="shrink min-w-0 text-[12px] font-medium text-on-blackout line-clamp-1">{p.hud.title}</Text>
      <If when={p.hud.detail}>
        {text => <Text class="shrink min-w-0 text-[12px] text-on-blackout/65 tabular-nums line-clamp-1">{text()}</Text>}
      </If>
    </View>
  );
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

  let surface: ViewRef | undefined;
  const expanded = signal(false);
  const closing = signal(false);
  const progress = createAnimatedValue(0);
  const dragOver = signal(false);
  const dragCount = signal(0);
  const message = signal("");

  const showAwake = () => p.context.showAwake !== false;
  const showMediaHud = () => p.context.showMediaHud !== false;

  const items = resource(() => p.revision, () => Bip.request({ method: "island.list" }) as Promise<Activity[]>);
  poll(items, 500, () => !!items()?.some(item => item.finished || item.when));

  const activeHud = computed<ParsedHud | undefined>(() => resolveHud(notice(), showMediaHud()));

  const summary = computed(() => {
    const hud = activeHud();
    if (hud) return [hud.label];
    const rows = items() ?? [];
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
    const [first, second] = slots;
    return first && (second ? [first.brief, second.brief] : [first.title, first.detail]);
  });

  const visible = () => !!notch() || expanded() || closing() || dragOver() || !!activeHud() || !!summary();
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
    if (reduceMotion()) {
      progress.set(open ? 1 : 0);
      closing.set(false);
    } else {
      const duration = open ? 390 : 290;
      const bezier: [number, number, number, number] = open ? [0.25, 0.05, 0.12, 1] : [0.4, 0, 0.2, 1];
      surface?.animateLayout({ type: "bezier", bezier, duration });
      closing.set(!open);
      void progress.timing(open ? 1 : 0, { duration, easing: Easing.bezier(...bezier) }).then(({ finished }) => {
        if (!disposed && finished && !open) closing.set(false);
      });
    }
    expanded.set(open);
    message.set("");
  }
  function hover(inside: boolean) {
    cancel();
    if (p.openOn !== "click" && inside !== expanded()) {
      if (inside && closing()) return resize(true);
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

  const collapsedStyle = computed(() => {
    const n = notch();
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
  const surfaceStyle = computed(() => expanded() ? {
    width: islandWidth,
    maxHeight: frame.height,
    borderBottomLeftRadius: radius.island,
    borderBottomRightRadius: radius.island,
  } : collapsedStyle());

  const surfaceClass = computed(() => {
    const base = "overflow-hidden bg-blackout text-on-blackout";
    if (dragOver()) return `${base} border-x border-b border-primary`;
    if (expanded() || activeHud() || !notch()) return `${base} border-x border-b border-island-border`;
    return base;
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
          ref={ref => { surface = ref; }}
          testID="island-surface"
          accessibilityLabel="Dynamic Island, drop files here"
          class={surfaceClass()}
          style={{ ...surfaceStyle(), transitionProperty: "border-radius", transitionDuration: reduceMotion() ? 0 : 220 }}
          onPress={closing() ? open : undefined}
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
            when={expanded() || closing()}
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
              progress={progress}
              handle={collapsedStyle()}
              closing={closing()}
              revision={p.revision}
              items={items() ?? []}
              message={String(message() || items.error() || "")}
              hud={
                <If when={activeHud()}>
                  {hud => (
                    <View
                      testID="island-expanded-hud"
                      style={islandGlass()}
                      class="shrink-0 h-9 rounded-full bg-island-tile"
                    >
                      <HudBar hud={hud()} />
                    </View>
                  )}
                </If>
              }
              modules={p.context.modules ?? DEFAULT_MODULES}
              showAwake={showAwake()}
              showServers={p.context.showServers !== false}
              showShelf={p.context.showShelf !== false}
              dragOver={dragOver()}
              notchWidth={notch()?.size.width ?? 0}
              topBarHeight={notch()?.size.height ?? 32}
              maxHeight={frame.height - 1}
              onCopyStack={detail => announce("Copied", detail)}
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
