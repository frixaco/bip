import { ErrorBoundary, Text, View, cleanup, signal, type Bounds } from "nsh";
import { Button } from "nsh/base";
import { Window, displays } from "nsh/desktop";
import { Bip } from "bip-native";

type Status = { active: boolean; progress: number; warning: string | null };
const windowId = (id: string) => `cleaning-${id}`;

function sameFrame(a: Bounds, b: Bounds) {
  return a.origin.x === b.origin.x && a.origin.y === b.origin.y &&
    a.size.width === b.size.width && a.size.height === b.size.height;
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
      // Ask immediately even if the start reply is lost. Stop again after it
      // settles in case the first stop reached the kernel before the start.
      if (starting) await Promise.allSettled([starting, Bip.cleaning("stop")]);
      if (requested && (await Bip.cleaning("stop") as Status).active) {
        throw Error("The keyboard is still locked");
      }
      finish(warning);
    } catch (error) {
      if (disposed || finished) return;
      releasing = false;
      stopping.set(false);
      problem.set(`${String(error)}. Press Escape five times or try Unlock again.`);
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
      if (!disposed) void release(String(error));
    } finally {
      starting = undefined;
      pendingSince = 0;
    }
  }

  function tick() {
    if (disposed || finished) return;
    const now = performance.now();
    // Last resort for a broken bridge: don't strand black windows after the
    // kernel's mandatory 30-second prototype guard has expired.
    if (now - opened > 37000) {
      void release();
      return finish("Lost contact with the cleaning guard");
    }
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
    try { tick(); } catch (error) { void release(String(error)); }
  }, 100);
  cleanup(() => {
    disposed = true;
    clearInterval(timer);
    void release();
  });

  return <ErrorBoundary fallback={error => {
    queueMicrotask(() => void release(String(error)));
    return null;
  }}>
    <Each of={screens} key={screen => screen.id}>{screen => (
      <Window id={windowId(screen().id)} title="Cleaning Mode" kind="panel" frame="none"
        display={screen().id} defaultSize={screen().bounds.size} defaultPosition={screen().bounds.origin}
        level="screenSaver" workspaces="all" pointerEvents="auto" transparent shadow={false}
        activate={false} focusable={false} movable={false} resizable={false} closable={false}
        closeOnBlur={false} closeOnEscape={false} onOpenChange={() => void release("Cleaning window closed")}>
        <View testID={`cleaning-display-${screen().id}`} onLayout={({ bounds }) => {
          if (bounds.size.width > 0 && bounds.size.height > 0) laidOut.add(screen().id);
          else laidOut.delete(screen().id);
        }} class={visible() ? "flex-1 items-end pt-10 pr-6 bg-blackout/5" : "flex-1 items-center justify-center bg-blackout"}>
          <View class={`items-center bg-blackout rounded-2xl ${visible() ? "p-4 gap-2" : "p-6 gap-4"}`}>
            <Text role="header" class={`font-semibold text-on-blackout ${visible() ? "text-base" : "text-2xl"}`}>
              {stopping() ? "Unlocking…" : progress() === null ? "Preparing to lock…" : "Keyboard locked"}
            </Text>
            <Text class="text-sm text-on-blackout/80">Press Escape five times to unlock.</Text>
            <View class="flex-row gap-2" accessibilityLabel={`${progress() ?? 0} of 5 Escape presses`}>
              <Each of={[1, 2, 3, 4, 5]}>{n => <View class={`rounded-full ${visible() ? "size-2" : "size-3"}`}
                classList={{ "bg-on-blackout": n() <= (progress() ?? 0), "bg-on-blackout/30": n() > (progress() ?? 0) }} />}</Each>
            </View>
            <If when={problem()}><Text class="max-w-80 text-center text-sm text-on-blackout">{problem()}</Text></If>
            <Button testID={`cleaning-unlock-${screen().id}`} accessibilityLabel="Unlock" disabled={stopping()}
              onPress={() => void release()} class="h-9 w-36 rounded-xl items-center justify-center bg-on-blackout hover:opacity-90 active:opacity-75">
              <Text class="text-sm font-semibold text-blackout">Unlock</Text>
            </Button>
            <Button testID={`cleaning-visibility-${screen().id}`} accessibilityLabel={visible() ? "Black out screens" : "Show screens"}
              onPress={() => visible.update(v => !v)} class="h-7 px-3 rounded-lg justify-center hover:bg-on-blackout/15">
              <Text class="text-xs text-on-blackout">{visible() ? "Black out screens" : "Show screens"}</Text>
            </Button>
            <Text class="text-xs text-on-blackout/70">This prototype unlocks after 30 seconds.</Text>
          </View>
        </View>
      </Window>
    )}</Each>
  </ErrorBoundary>;
}
