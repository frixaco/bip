import { ErrorBoundary, Text, View, cleanup, signal, type Bounds } from "nsh";
import { Button } from "nsh/base";
import { Window, displays } from "nsh/desktop";
import { Bip } from "bip-native";
import { Icon } from "../../ui";

type Status = { active: boolean; progress: number; warning: string | null };

const ESCAPE_STEPS = [0, 1, 2, 3, 4] as const;
const STOP_WAIT_MS = 500;
const windowId = (id: string) => `cleaning-${id}`;

function cleanError(error: unknown): string {
  return String(error).replace(/^Error:\s*/, "");
}

function sameFrame(a: Bounds, b: Bounds) {
  return a.origin.x === b.origin.x && a.origin.y === b.origin.y &&
    a.size.width === b.size.width && a.size.height === b.size.height;
}

function ProgressDots(p: { id: string; count: number; compact?: boolean }) {
  const sizeClass = () => p.compact ? "size-1.5" : "size-2";
  return (
    <View
      testID={`cleaning-progress-${p.id}`}
      accessibilityLabel={`${p.count} of 5 Escape presses`}
      class={`flex-row items-center ${p.compact ? "gap-1.5" : "gap-2"}`}
    >
      <Each of={ESCAPE_STEPS}>
        {step => (
          <View
            testID={`cleaning-dot-${p.id}-${step()}`}
            class={`${sizeClass()} rounded-full ${step() < p.count ? "bg-on-blackout" : "border border-on-blackout/55"}`}
          />
        )}
      </Each>
    </View>
  );
}

// Mount at the app root only in response to an explicit cleaning command.
export function Cleaning(p: { close: (warning?: string) => void }) {
  const screens = displays();
  const laidOut = new Set<string>();
  const progress = signal<number | null>(null);
  const visible = signal(false);
  const stopping = signal(false);
  const problem = signal("");
  const opened = performance.now();
  let disposed = false, finished = false, releasing = false, requested = false;
  let pendingSince = 0;
  let starting: Promise<Status> | undefined;

  function finish(warning?: string) {
    if (finished) return;
    finished = true;
    clearInterval(timer);
    if (!disposed) p.close(warning);
  }

  async function release(warning?: string) {
    if (finished || releasing) return;
    releasing = true;
    if (!disposed) stopping.set(true);
    try {
      if (!requested) {
        finish(warning);
        return;
      }
      // Ask immediately even if the start reply is lost or stalled. If start
      // is still in flight, wait briefly so a normal race settles cleanly,
      // and always send a trailing stop if a stalled start resolves later.
      const pendingStart = starting;
      if (pendingStart) {
        void pendingStart.then(
          state => { if (state?.active) void Bip.cleaning("stop").catch(() => {}); },
          () => {},
        );
        await Promise.allSettled([
          Bip.cleaning("stop"),
          Promise.race([
            pendingStart.catch(() => {}),
            new Promise(resolve => setTimeout(resolve, STOP_WAIT_MS)),
          ]),
        ]);
      }
      if ((await Bip.cleaning("stop") as Status).active) {
        throw Error("The keyboard is still locked");
      }
      finish(warning);
    } catch (error) {
      if (disposed || finished) return;
      releasing = false;
      stopping.set(false);
      problem.set(cleanError(error));
    }
  }

  async function read() {
    pendingSince = performance.now();
    try {
      if (!requested) {
        requested = true;
        starting = Bip.cleaning("start") as Promise<Status>;
      }
      const state = await (starting ?? Bip.cleaning("status")) as Status;
      if (disposed || releasing || finished) return;
      if (!state.active) return finish(state.warning || problem() || undefined);
      progress.set(state.progress);
    } catch (error) {
      if (!disposed) void release(cleanError(error));
    } finally {
      starting = undefined;
      pendingSince = 0;
    }
  }

  function tick() {
    if (disposed || finished) return;
    const now = performance.now();
    if (releasing) return;
    const current = displays();
    if (!screens.length || current.length !== screens.length || screens.some(screen =>
      !current.some(d => d.id === screen.id && sameFrame(d.bounds, screen.bounds)))) {
      return void release("The display arrangement changed");
    }
    // A Window ref alone does not mean its first frame is visible yet.
    const covered = screens.every(screen => {
      const state = Window.get(windowId(screen.id))?.state();
      return laidOut.has(screen.id) && state?.visible && sameFrame(state.contentBounds, screen.bounds);
    });
    if (!requested && now - opened > 2000) return void release("Cleaning windows took too long to open");
    if (!covered) {
      if (requested) void release("Could not cover every display");
    } else if (!pendingSince) void read();
    else if (now - pendingSince > 4000) void release("The cleaning guard did not respond");
  }

  const timer = setInterval(() => {
    try { tick(); } catch (error) { void release(cleanError(error)); }
  }, 100);
  cleanup(() => {
    disposed = true;
    clearInterval(timer);
    void release();
  });

  const count = () => Math.max(0, Math.min(5, progress() ?? 0));
  const status = () => stopping() ? "Unlocking…" : progress() === null ? "Locking…" : "Keyboard Locked";
  const unlock = "rounded-full bg-on-blackout hover:bg-on-blackout/90 active:bg-on-blackout/75 items-center justify-center disabled:opacity-50";
  const visibility = "h-7 px-3 rounded-full border border-on-blackout/25 hover:bg-on-blackout/10 active:bg-on-blackout/20 items-center justify-center";

  return (
    <ErrorBoundary fallback={error => {
      queueMicrotask(() => void release(cleanError(error)));
      return null;
    }}>
      <Each of={screens} key={screen => screen.id}>
        {screen => (
          <Window
            id={windowId(screen().id)}
            title="Cleaning Mode"
            kind="panel"
            frame="none"
            display={screen().id}
            defaultSize={screen().bounds.size}
            defaultPosition={screen().bounds.origin}
            level="screenSaver"
            workspaces="all"
            pointerEvents="auto"
            transparent
            shadow={false}
            activate={false}
            focusable={false}
            movable={false}
            resizable={false}
            closable={false}
            closeOnBlur={false}
            closeOnEscape={false}
            onOpenChange={e => { if (!e.open) void release("Cleaning window closed"); }}
          >
            <View
              testID={`cleaning-display-${screen().id}`}
              onLayout={({ bounds }) => {
                if (bounds.size.width > 0 && bounds.size.height > 0) laidOut.add(screen().id);
                else laidOut.delete(screen().id);
              }}
              class={visible()
                ? "flex-1 items-end justify-end p-6 bg-blackout/5"
                : "flex-1 items-center justify-center bg-blackout"}
            >
              <If
                when={visible()}
                else={
                  <>
                    <View testID={`cleaning-overlay-${screen().id}`} role="region" accessibilityLabel="Cleaning overlay" class="items-center gap-4">
                      <Icon name="keyboard" size={32} tone="on-blackout" testID={`cleaning-icon-${screen().id}`} accessibilityLabel="Keyboard locked icon" />
                      <Text role="header" class="text-[20px] font-medium text-on-blackout">
                        {status()}
                      </Text>
                      <View class="flex-row items-center gap-3">
                        <Text class="text-[13px] text-on-blackout/75">Esc × 5</Text>
                        <ProgressDots id={screen().id} count={count()} />
                      </View>
                      <If when={problem()}>
                        <Text class="max-w-72 text-center text-[12px] text-destructive">{problem()}</Text>
                      </If>
                      <Button
                        testID={`cleaning-unlock-${screen().id}`}
                        accessibilityLabel="Unlock"
                        disabled={stopping()}
                        onPress={() => void release()}
                        class={`mt-1 h-9 px-6 ${unlock}`}
                      >
                        <Text class="text-[13px] font-medium text-blackout">Unlock</Text>
                      </Button>
                    </View>
                    <Button
                      testID={`cleaning-visibility-${screen().id}`}
                      accessibilityLabel="Keep screen visible"
                      onPress={() => visible.set(true)}
                      class={`absolute bottom-6 right-6 ${visibility}`}
                    >
                      <Text class="text-[12px] text-on-blackout/80">Keep screen visible</Text>
                    </Button>
                  </>
                }
              >
                <View
                  testID={`cleaning-compact-${screen().id}`}
                  role="region"
                  accessibilityLabel="Cleaning compact bar"
                  class="rounded-[16px] bg-blackout border border-on-blackout/20 px-4 py-3 gap-2.5"
                >
                  <View class="flex-row items-center justify-between gap-5">
                    <View class="flex-row items-center gap-2">
                      <Icon name="keyboard" size={16} tone="on-blackout" testID={`cleaning-icon-${screen().id}`} accessibilityLabel="Keyboard locked icon" />
                      <Text role="header" class="text-[13px] font-medium text-on-blackout">{status()}</Text>
                    </View>
                    <Button
                      testID={`cleaning-visibility-${screen().id}`}
                      accessibilityLabel="Black out screens"
                      onPress={() => visible.set(false)}
                      class={visibility}
                    >
                      <Text class="text-[12px] text-on-blackout/80">Black out screens</Text>
                    </Button>
                  </View>
                  <View class="flex-row items-center justify-between gap-5">
                    <View class="flex-row items-center gap-3">
                      <Text class="text-[12px] text-on-blackout/75">Esc × 5</Text>
                      <ProgressDots id={screen().id} count={count()} compact />
                    </View>
                    <Button
                      testID={`cleaning-unlock-${screen().id}`}
                      accessibilityLabel="Unlock"
                      disabled={stopping()}
                      onPress={() => void release()}
                      class={`h-7 px-4 ${unlock}`}
                    >
                      <Text class="text-[12px] font-medium text-blackout">Unlock</Text>
                    </Button>
                  </View>
                  <If when={problem()}>
                    <Text class="max-w-72 text-[11px] text-destructive">{problem()}</Text>
                  </If>
                </View>
              </If>
            </View>
          </Window>
        )}
      </Each>
    </ErrorBoundary>
  );
}
