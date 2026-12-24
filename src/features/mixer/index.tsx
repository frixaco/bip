import { List, Text, View, batch, cleanup, computed, effect, keymap, signal, untracked } from "nsh";
import { Button, Select, Slider } from "nsh/base";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import type { AudioAction as Action, AudioDraft as Draft, AudioSnapshot as Snapshot } from "../../state/audio";
import { BackButton } from "../../ui";
import { Control } from "../../ui/Controls";
import { searchBar } from "../../ui/tokens";

const button = "h-7 items-center justify-center border border-border focus-visible:bg-accent disabled:opacity-50";

function Level(p: {
  id: string; name: string; master?: boolean; volume: number | null; muted: boolean | null;
  canAdjust: boolean; canMute: boolean; busy: boolean; draft?: Draft;
  preview: (draft?: Draft) => void; send: (action: Action, id: string, value: number) => void;
}) {
  const key = () => p.master ? `output-${p.id}` : `app-${p.id}`;
  const editing = () => p.draft?.key === key();
  const value = () => editing() ? p.draft!.value : p.volume;
  const boosted = () => !p.muted && (value() ?? 0) > 100;
  const toggle = () => p.muted ? "Unmute" : "Mute";
  return <View class="flex-1 flex-row items-center gap-2">
    <If when={p.volume !== null && (!p.master || p.canAdjust)} else={
      <Text class="flex-1 text-xs text-muted-foreground">{p.volume === null ? "Volume unavailable" : `${p.volume}% · Read-only`}</Text>
    }>
      {/* Disabling the editing thumb during a write drops keyboard focus after one arrow press. */}
      <Slider testID={`mixer-volume-${key()}`} accessibilityLabel={`${p.name} volume${p.muted ? ", muted" : boosted() ? ", boosted" : ""}`}
        min={0} max={p.master ? 100 : 200} step={1} value={value()} disabled={!p.canAdjust || (p.busy && !editing())}
        onChange={({ value }) => {
          if (!p.busy && typeof value === "number") p.preview({ key: key(), value });
        }}
        onChangeEnd={({ value }) => {
          if (p.busy || typeof value !== "number" || !editing()) return;
          if (value === p.volume) return p.preview();
          p.send(p.master ? "volume" : "app-volume", p.id, value);
        }}
        class="flex-1 flex-row gap-2 items-center" trackClass="h-7 flex-1 justify-center px-2"
        indicatorClass="h-1 bg-border"
        rangeClass={p.muted || !p.canAdjust ? "bg-muted-foreground/50" : "bg-primary"}
        thumbClass="size-3 bg-popover border border-foreground disabled:opacity-60">
        <Text class="w-12 text-right text-[12px] tabular-nums text-muted-foreground">{`${boosted() ? "↑" : ""}${value()}%`}</Text>
      </Slider>
    </If>
    <If when={p.master && !p.canMute && p.muted !== null}>
      <Text class="text-xs text-muted-foreground">{p.muted ? "Muted" : "Sound on"}</Text>
    </If>
    <If when={p.muted !== null && (!p.master || p.canMute)}>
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
  const blocked = () => busy() || !!readError();
  const retrying = signal(false);
  let disposed = false, refreshing = false, revision = 0;
  cleanup(() => { disposed = true; });

  async function refresh(manual = false) {
    if (busy() || draft() || choosing()) return;
    if (manual) retrying.set(true);
    if (refreshing) return;
    refreshing = true;
    const before = revision;
    try {
      const next = await Bip.audio("snapshot", "", 0) as Snapshot;
      if (disposed || before !== revision || draft() || choosing()) return;
      snapshot.set(next);
      readError.set("");
      if (retrying()) error.set("");
    } catch (e) {
      if (!disposed && before === revision && !draft() && !choosing()) readError.set(String(e));
    } finally {
      refreshing = false;
      if (!disposed) retrying.set(false);
    }
  }

  // Preview a drag in the view; only its final value crosses the bridge. A
  // snapshot requested before this change must never overwrite the result.
  async function send(action: Action, id: string, value: number) {
    if (disposed || blocked() || !id) return;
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
      if (!disposed) batch(() => {
        draft.set(undefined);
        busy.set(false);
      });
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
    const timer = setInterval(() => void refresh(), 1000);
    return () => clearInterval(timer);
  });
  effect(() => {
    if (!choosing()) keymap.bind("escape", () => p.back(), { when: "always" });
  });

  const devices = computed(() => snapshot()?.outputs.map(d => ({
    value: String(d.id), title: d.bluetooth ? `${d.name} · Bluetooth` : d.name,
  })) ?? []);
  const selected = () => snapshot()?.selected?.toString() ?? null;
  const output = computed(() => devices().find(d => d.value === selected())?.title);
  const message = computed(() => (readError() && snapshot() ? "Levels out of date. " : "") + (readError() || error()).replace(/^Error: /, ""));
  return <View class="flex-1" testID="mixer">
    <View class={searchBar}>
      <BackButton id="mixer-back" back={p.back} />
      <Text role="header" class="flex-1 text-[17px] font-semibold text-foreground">Volume Mixer</Text>
      <If when={busy()}><Text class="text-xs text-muted-foreground">Updating…</Text></If>
      <Control id="mixer-privacy" label="Audio Privacy…" press={privacy} />
    </View>
    <If when={message()}>
      <View class="px-3 pt-1.5 flex-row items-center gap-2">
        <Text testID="mixer-error" accessibilityLiveRegion="polite" class="flex-1 line-clamp-2 text-xs text-destructive">{message()}</Text>
        <Control id="mixer-refresh" label={retrying() ? "Refreshing…" : "Refresh"} disabled={retrying() || busy()} press={() => refresh(true)} />
      </View>
    </If>
    <If when={snapshot()} else={
      <View class="flex-1 items-center justify-center">
        <Text accessibilityLiveRegion="polite" class="text-sm text-muted-foreground">{readError() ? "Audio unavailable" : "Loading audio…"}</Text>
      </View>
    }>{state => <>
      <List testID="mixer-apps" accessibilityLabel="Apps with audio connections" class="flex-1" contentClass="px-5 py-1"
        each={state().apps} keyExtractor={app => app.id} estimatedItemSize={50}
        empty={<View class="pt-20 px-4 gap-1.5 items-center">
          <Text class="text-center text-sm font-medium text-foreground">{state().warning || "No apps connected to audio"}</Text>
          <If when={state().warning?.includes("System Audio Recording")}>
            <Text class="text-center text-xs text-muted-foreground">For app volume, check Bip’s access in Audio Privacy.</Text>
          </If>
          <If when={!selected()}>
            <Text class="text-center text-xs text-muted-foreground">{devices().length ? "Choose an output below." : "Connect speakers or headphones to adjust volume."}</Text>
          </If>
        </View>}>
        {app => <View class="py-1.5 border-b border-border">
          <View class="flex-row items-center gap-2">
            <View class="w-40 flex-row gap-1.5 items-center" accessibilityLabel={`${app().name}, ${app().playing ? "playing" : "idle"}`}>
              <Text class="text-[11px] text-muted-foreground">{app().playing ? "•" : "○"}</Text>
              <Text style={{ textOverflow: "ellipsis-middle" }} class="flex-1 line-clamp-1 text-[13px] text-foreground">{app().name}</Text>
            </View>
            <Level id={app().id} name={app().name} volume={app().volume} muted={app().muted}
              canAdjust={app().can_mix} canMute={app().can_mix} busy={blocked()} draft={draft()} preview={draft.set} send={send} />
            <View class="w-12">
              <If when={app().tapped}>
                <Button testID={`mixer-reset-${app().id}`} accessibilityLabel={`Reset ${app().name} volume`} disabled={blocked()}
                  class={button} onPress={() => send("reset", app().id, 0)}>
                  <Text class="text-[12px] text-foreground">Reset</Text>
                </Button>
              </If>
            </View>
          </View>
          <If when={app().warning}><Text class="pl-4 text-xs text-muted-foreground">{app().warning}</Text></If>
        </View>}
      </List>
      <View class="px-3 py-2 flex-row gap-3 items-center border-t border-border">
        <View class="gap-1">
          <Text class="text-[11px] text-muted-foreground">Output</Text>
          <Select testID="mixer-output" accessibilityLabel="Output device" items={devices()} value={selected()}
            disabled={blocked() || !devices().length} onOpenChange={({ open }) => choosing.set(open)}
            onChange={({ value }) => { if (value && value !== selected()) void send("output", value, 0); }}
            placement="top" cover={false} popupClass="w-80 border border-border p-1 bg-popover" listClass="max-h-60"
            itemClass="group px-2 py-1.5 focus:bg-accent"
            renderItem={entry => <View class="flex-row items-center gap-2">
              <Text class="w-4 text-foreground opacity-0 group-selected:opacity-100">✓</Text>
              <Text style={{ textOverflow: "ellipsis-middle" }} class="flex-1 line-clamp-1 text-[12px] text-foreground">{entry.title}</Text>
            </View>}
            trigger={<View class="w-52 h-7 flex-row items-center gap-2 px-2 border border-border bg-background disabled:opacity-50">
              <Text style={{ textOverflow: "ellipsis-middle" }} class="flex-1 line-clamp-1 text-[12px] text-foreground">{output() ?? (devices().length ? "Choose output" : "No outputs")}</Text>
              <If when={devices().length}><Text class="text-muted-foreground">▾</Text></If>
            </View>} />
        </View>
        <View class="flex-1 gap-1">
          <Text class="text-xs text-muted-foreground">Master volume</Text>
          <View class="flex-row h-8">
            <Level master id={selected() ?? ""} name="Master" volume={state().volume} muted={state().muted}
              canAdjust={state().can_set_volume} canMute={state().can_mute} busy={blocked() || !selected()}
              draft={draft()} preview={draft.set} send={send} />
          </View>
        </View>
      </View>
    </>}</If>
  </View>;
}
