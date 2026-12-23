import { List, Text, View, cleanup, computed, effect, keymap, signal, untracked } from "nsh";
import { Button, Select, Slider } from "nsh/base";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { Control } from "./Controls";
import { searchBar } from "./tokens";

type App = {
  id: string; name: string; playing: boolean; volume: number; muted: boolean;
  tapped: boolean; can_mix: boolean; warning: string | null;
};
type Snapshot = {
  outputs: { id: number; name: string; bluetooth: boolean }[];
  selected: number | null; volume: number | null; can_set_volume: boolean;
  muted: boolean | null; can_mute: boolean; apps: App[]; warning: string | null;
};
type Action = "output" | "volume" | "mute" | "app-volume" | "app-mute" | "reset";
type Draft = { key: string; value: number };
const button = "h-8 items-center justify-center rounded-lg hover:bg-keycap active:bg-accent focus-visible:bg-accent disabled:opacity-50";

function Level(p: {
  id: string; name: string; master?: boolean; volume: number | null; muted: boolean | null;
  canAdjust: boolean; canMute: boolean; busy: boolean; draft?: Draft;
  preview: (draft: Draft) => void; send: (action: Action, id: string, value: number) => void;
}) {
  const key = () => p.master ? `output-${p.id}` : `app-${p.id}`;
  const value = () => p.draft?.key === key() ? p.draft.value : p.volume;
  const toggle = () => p.muted ? "Unmute" : "Mute";
  return <View class="flex-1 flex-row items-center gap-2">
    <If when={p.volume !== null} else={<Text class="flex-1 text-xs text-muted-foreground">Volume unavailable</Text>}>
      <Slider testID={`mixer-volume-${key()}`} accessibilityLabel={`${p.name} volume`}
        min={0} max={p.master ? 100 : 200} step={1} value={value()} disabled={p.busy || !p.canAdjust}
        onChange={({ value }) => {
          if (typeof value === "number") p.preview({ key: key(), value });
        }}
        onChangeEnd={({ value }) => {
          if (typeof value === "number" && p.draft?.key === key()) {
            p.send(p.master ? "volume" : "app-volume", p.id, value);
          }
        }}
        class="flex-1 flex-row gap-2 items-center" trackClass="h-8 flex-1 justify-center px-2"
        indicatorClass="h-1.5 rounded-full bg-border"
        rangeClass={p.muted || !p.canAdjust ? "rounded-full bg-muted-foreground/50" : "rounded-full bg-primary"}
        thumbClass="size-4 rounded-full bg-popover border border-muted-foreground shadow-sm focus-visible:outline-2 focus-visible:outline-primary disabled:opacity-60">
        <Text class="w-11 text-right text-[12px] tabular-nums text-muted-foreground">{`${value()}%`}</Text>
      </Slider>
    </If>
    <If when={p.muted !== null}>
      <Button testID={`mixer-mute-${key()}`} accessibilityLabel={`${toggle()} ${p.name}`}
        class={`${button} w-16 selected:bg-accent`} selected={!!p.muted} disabled={p.busy || !p.canMute}
        onPress={() => p.send(p.master ? "mute" : "app-mute", p.id, p.muted ? 0 : 1)}>
        <Text class={`text-[13px] font-medium ${p.muted ? "text-primary" : "text-foreground"}`}>{toggle()}</Text>
      </Button>
    </If>
  </View>;
}

export function Mixer(p: { back: () => void }) {
  const win = currentWindow();
  const visible = computed(() => win.state()?.visible);
  const snapshot = signal<Snapshot>();
  const draft = signal<Draft>();
  const busy = signal(false);
  const choosing = signal(false);
  const error = signal("");
  const readError = signal("");
  let disposed = false, refreshing = false, revision = 0;
  cleanup(() => { disposed = true; });

  async function refresh() {
    if (refreshing || busy() || draft() || choosing()) return;
    refreshing = true;
    const before = revision;
    try {
      const next = await Bip.audio("snapshot", "", 0) as Snapshot;
      if (disposed || before !== revision || draft() || choosing()) return;
      snapshot.set(next);
      readError.set("");
    } catch (e) {
      if (!disposed && before === revision) readError.set(String(e));
    } finally {
      refreshing = false;
    }
  }

  // Preview a drag in the view; only its final value crosses the bridge. A
  // snapshot requested before this change must never overwrite the result.
  async function send(action: Action, id: string, value: number) {
    if (disposed || busy() || !id) return;
    revision++;
    busy.set(true);
    error.set("");
    try {
      const next = await Bip.audio(action, id, value) as Snapshot;
      if (!disposed) {
        snapshot.set(next);
        readError.set("");
      }
    } catch (e) {
      if (!disposed) error.set(String(e));
    } finally {
      if (!disposed) {
        draft.set(undefined);
        busy.set(false);
      }
    }
  }

  async function privacy() {
    try {
      await Bip.provider("audio");
    } catch (e) {
      if (!disposed) error.set(String(e));
    }
  }

  effect(() => {
    if (!visible()) return;
    untracked(() => void refresh());
    const timer = setInterval(refresh, 1000);
    return () => clearInterval(timer);
  });
  effect(() => {
    if (!choosing()) keymap.bind("escape", () => p.back(), { when: "always" });
  });

  const devices = computed(() => snapshot()?.outputs.map(d => ({
    value: String(d.id), title: d.bluetooth ? `${d.name} · Bluetooth` : d.name,
  })) ?? []);
  const selected = () => snapshot()?.selected?.toString() ?? null;
  const output = () => devices().find(d => d.value === selected())?.title;
  return <View class="flex-1" testID="mixer">
    <View class={searchBar}>
      <Button testID="mixer-back" accessibilityLabel="Back" onPress={p.back} class={`${button} w-8`}>
        <Text class="text-xl text-muted-foreground">←</Text>
      </Button>
      <Text role="header" class="flex-1 text-[17px] font-semibold text-foreground">Volume Mixer</Text>
      <If when={busy()}><Text class="text-xs text-muted-foreground">Updating…</Text></If>
      <Control id="mixer-privacy" label="Audio Privacy…" press={privacy} />
    </View>
    <If when={error() || readError()}>
      <Text testID="mixer-error" class="px-5 pt-2 text-xs text-destructive">{error() || readError()}</Text>
    </If>
    <If when={snapshot()} else={
      <View class="flex-1 items-center justify-center">
        <Text class="text-sm text-muted-foreground">{readError() ? "Audio unavailable" : "Loading audio…"}</Text>
      </View>
    }>{state => <>
      <List testID="mixer-apps" accessibilityLabel="Apps with audio connections" class="flex-1" contentClass="px-5 py-1"
        each={state().apps} keyExtractor={app => app.id} estimatedItemSize={50}
        empty={<Text class="pt-20 px-4 text-center text-sm text-muted-foreground">{state().warning || "No apps connected to audio"}</Text>}>
        {app => <View class="py-2 border-b border-border">
          <View class="flex-row items-center gap-2">
            <View class="w-44 flex-row gap-2 items-center" accessibilityLabel={`${app().name}, ${app().playing ? "playing" : "idle"}`}>
              <View class={`size-2 rounded-full ${app().playing ? "bg-primary" : "border border-muted-foreground"}`} />
              <Text class="flex-1 line-clamp-1 text-[14px] font-medium text-foreground">{app().name}</Text>
            </View>
            <Level id={app().id} name={app().name} volume={app().volume} muted={app().muted}
              canAdjust={app().can_mix} canMute={app().can_mix} busy={busy()} draft={draft()} preview={draft.set} send={send} />
            <View class="w-12">
              <If when={app().tapped}>
                <Button testID={`mixer-reset-${app().id}`} accessibilityLabel={`Reset ${app().name} volume`} disabled={busy()}
                  class={button} onPress={() => send("reset", app().id, 0)}>
                  <Text class="text-[13px] text-primary">Reset</Text>
                </Button>
              </If>
            </View>
          </View>
          <If when={app().warning}><Text class="pl-4 text-xs text-muted-foreground">{app().warning}</Text></If>
        </View>}
      </List>
      <View class="px-5 py-3.5 flex-row gap-4 items-center border-t border-border">
        <View class="gap-1">
          <Text class="text-xs text-muted-foreground">Output</Text>
          <Select testID="mixer-output" accessibilityLabel="Output device" items={devices()} value={selected()}
            disabled={busy() || !devices().length} onOpenChange={({ open }) => choosing.set(open)}
            onChange={({ value }) => { if (value && value !== selected()) void send("output", value, 0); }}
            popupClass="rounded-xl border border-border p-1 bg-popover shadow-lg" listClass="max-h-60"
            itemClass="rounded-lg px-3 py-2 text-[13px] text-foreground selected:text-primary focus:bg-accent"
            trigger={<View class="w-56 h-8 flex-row items-center gap-2 px-2.5 rounded-lg bg-keycap hover:bg-accent focus-visible:bg-accent">
              <Text class="flex-1 line-clamp-1 text-[13px] text-foreground">{output() ?? (devices().length ? "Choose output" : "No outputs")}</Text>
              <Text class="text-muted-foreground">▾</Text>
            </View>} />
        </View>
        <View class="flex-1 gap-1">
          <Text class="text-xs text-muted-foreground">Master volume</Text>
          <View class="flex-row h-8">
            <Level master id={selected() ?? ""} name="Master" volume={state().volume} muted={state().muted}
              canAdjust={state().can_set_volume} canMute={state().can_mute} busy={busy() || !selected()}
              draft={draft()} preview={draft.set} send={send} />
          </View>
        </View>
      </View>
    </>}</If>
  </View>;
}
