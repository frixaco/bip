import { Image, Scroll, Text, View, cleanup, computed, keymap, resource, signal } from "nsh";
import { Button, Slider, Tooltip } from "nsh/base";
import { Menu, revealPath } from "nsh/desktop";
import { Bip, ExtensionSurface } from "bip-native";
import type { AudioApp, AudioSnapshot } from "../state/audio";
import { resetTime, type Limit } from "../state/limits";
import { poll, type SharedFeed, type Track } from "../state/media";
import { power, runPower } from "../state/power";
import { profile } from "../state/profile";

export type Provider = { id: string; name: string; limits: SharedFeed<Limit[]>; reset: () => boolean };
export type Activity = {
  id: string;
  title: string;
  progress: number | null;
  when: string | null;
  finished: boolean;
  agent?: "working" | "waiting" | "finished";
};
type Server = { id: string; name: string; pid: number; port: number | null; url: string | null };
type FileRef = { id: number; name: string; path: string; available: boolean };

export const feedback = "rounded-lg hover:bg-on-blackout/15 focus-visible:bg-on-blackout/25 active:opacity-70";
export const label = "text-on-blackout text-[13px] font-medium line-clamp-1";
const note = "text-on-blackout text-[12px] opacity-70 line-clamp-1";
const warning = "text-on-blackout/85 text-[12px] py-1";

function Hint(p: { text: string }) {
  return <Tooltip class="rounded-md bg-blackout border border-on-blackout/30 px-2 py-1">
    <Text class="max-w-[340px] text-on-blackout text-[12px] line-clamp-6">{p.text}</Text>
  </Tooltip>;
}

export function activityStatus(item: Activity) {
  if (item.agent === "waiting") return "Needs approval";
  if (item.agent === "working") return "Working";
  if (item.finished) return "Done";
  return item.progress === null ? "Active" : `${Math.round(100 * item.progress)}%`;
}

function AudioLevels() {
  const draft = signal<{ id: string; value: number }>();
  const busy = signal(false);
  const error = signal("");
  const idle = computed(() => !busy() && !draft());
  // A drag is local until release. Suspend snapshots so an earlier read
  // cannot replace the user's final level or retarget a recycled row.
  const state = resource<boolean, AudioSnapshot>(idle, () => Bip.audio("snapshot", "", 0) as Promise<AudioSnapshot>);
  poll(state, 1500, idle);
  let disposed = false;
  cleanup(() => { disposed = true; });
  async function send(action: "app-volume" | "app-mute" | "reset", id: string, value: number) {
    if (busy() || disposed) return;
    busy.set(true);
    error.set("");
    try {
      const next = await Bip.audio(action, id, value) as AudioSnapshot;
      if (!disposed) state.mutate(next);
    } catch (e) {
      if (!disposed) error.set(String(e));
    } finally {
      if (!disposed) { draft.set(undefined); busy.set(false); }
    }
  }
  const level = (app: AudioApp) => draft()?.id === app.id ? draft()!.value : app.volume;
  return <View>
    <If when={state()?.apps.length}><Text class={`px-2 pt-2 ${note}`}>App volume</Text></If>
    <Each of={state()?.apps} key={app => app.id}>{app => <View>
      <View class="flex-row items-center gap-1 px-2">
        <Text class={`w-[104px] ${label}`} tooltip={<Hint text={app().name} />}>{`${app().playing ? "● " : ""}${app().name}`}</Text>
        <Slider testID={`island-volume-${app().id}`} accessibilityLabel={`${app().name} volume`}
          min={0} max={200} step={1} value={level(app())} disabled={busy() || !app().can_mix}
          onChange={({ value }) => { if (typeof value === "number") draft.set({ id: app().id, value }); }}
          onChangeEnd={({ value }) => {
            if (typeof value === "number" && draft()?.id === app().id) void send("app-volume", app().id, value);
          }} class="flex-1 flex-row items-center" trackClass="h-8 flex-1 px-2 justify-center"
          indicatorClass="h-1 rounded-full bg-on-blackout/35" rangeClass="rounded-full bg-on-blackout"
          thumbClass="size-3 rounded-full bg-on-blackout focus-visible:outline-2 focus-visible:outline-primary disabled:opacity-50">
          <Text class={`w-10 text-right tabular-nums ${note}`}>{`${level(app())}%`}</Text>
        </Slider>
        <Button testID={`island-mute-${app().id}`} accessibilityLabel={`${app().muted ? "Unmute" : "Mute"} ${app().name}`}
          class={`h-8 w-16 items-center justify-center disabled:opacity-50 ${feedback}`} disabled={!idle() || !app().can_mix}
          onPress={() => send("app-mute", app().id, app().muted ? 0 : 1)}><Text class={label}>{app().muted ? "Unmute" : "Mute"}</Text></Button>
        <If when={app().tapped} else={<View class="w-14" />}>
          <Button testID={`island-reset-${app().id}`} accessibilityLabel={`Reset ${app().name} volume`} class={`h-8 w-14 items-center justify-center disabled:opacity-50 ${feedback}`}
            disabled={!idle()} onPress={() => send("reset", app().id, 0)}><Text class={label}>Reset</Text></Button>
        </If>
      </View>
      <If when={app().warning}><Text class={`px-2 ${warning}`}>{app().warning}</Text></If>
    </View>}</Each>
    <If when={String(error() || state.error() || state()?.warning || "")}>{text => <Text class={`px-2 ${warning}`}>{text()}</Text>}</If>
  </View>;
}

function Favorite(p: { id: string; name: string; press: () => void }) {
  const icon = resource(() => p.id, id => Bip.icon(id));
  return <Button testID={`island-app-${p.id}`} accessibilityLabel={p.name} tooltip={<Hint text={p.name} />} onPress={p.press}
    class={`size-9 items-center justify-center ${feedback}`}>
    <If when={icon()} else={<Text class={label}>{p.name.slice(0, 1)}</Text>}>
      {src => <Image src={src()} class="size-7" />}
    </If>
  </Button>;
}

function PowerControls(p: { perform: (action: Promise<unknown>) => void }) {
  const busy = signal(false);
  let disposed = false;
  cleanup(() => { disposed = true; });
  function send(action: string, value?: string) {
    if (busy()) return;
    busy.set(true);
    p.perform(runPower(action, value).finally(() => { if (!disposed) busy.set(false); }));
  }
  const button = `p-2 disabled:opacity-50 ${feedback}`;
  return <View>
    <View class="flex-row items-center gap-1 pl-2">
      <Text class={label}>Keep Awake</Text>
      <Text class={`flex-1 pl-1 tabular-nums ${note}`}>{power().label}</Text>
      <If when={power().active && power().lid}><Text class={label}>Lid may close</Text></If>
      <If when={!power().active}>
        <Button testID="island-keep-awake-2h" accessibilityLabel="Keep Awake for 2 Hours" class={button}
          disabled={busy()} onPress={() => send("start", "2h")}><Text class={label}>Start for 2h</Text></Button>
      </If>
      <If when={power().active && power().remaining !== null}>
        <Button testID="island-keep-awake-extend" accessibilityLabel="Extend Keep Awake by 30 Minutes" class={button}
          disabled={busy()} onPress={() => send("extend", "30m")}><Text class={label}>+30m</Text></Button>
      </If>
      <Button testID="island-keep-awake-toggle" accessibilityLabel={power().active ? "Stop Keep Awake" : "Start Keep Awake"}
        class={button} disabled={busy()} onPress={() => send(power().active ? "stop" : "start")}>
        <Text class={label}>{power().active ? "Stop" : "Start"}</Text>
      </Button>
    </View>
    <If when={power().active && power().warning}>{text => <Text class={`px-2 ${warning}`}>{text()}</Text>}</If>
  </View>;
}

// This subtree (and in particular the process scan) only lives while expanded.
export function Expanded(p: {
  revision: number;
  items: Activity[];
  message: string;
  usageEnabled: () => boolean;
  close: () => void;
  settings: () => void;
  track?: Track;
  media: (action: string) => void;
  providers: Provider[];
  perform: (action: Promise<unknown>) => void;
}) {
  const servers = resource(() => Bip.request({ method: "servers.list" }) as Promise<Server[]>);
  poll(servers, 3000);
  const shelf = resource(() => p.revision, () => Bip.request({ method: "shelf.list" }) as Promise<FileRef[]>);
  const favorites = Bip.search("").filter(r => r.group === "Favorites" && r.kind === "Application");
  const settings = () => { p.close(); p.settings(); };
  keymap.bind({ escape: p.close, "mod+,": settings }, { when: "always" });

  function launch(id: string | null) {
    if (id && Bip.find(id)?.kind === "Application") p.perform(Bip.perform(id, "", "open", false, false, []));
  }

  function openActivity(item: Activity) {
    if (item.agent) p.perform(Bip.request({ method: "island.agent.open", id: item.id }));
    else launch(item.when);
  }

  function stop(id: string, force = false) {
    // The confirmation can outlive this panel. Only the visible list rescans.
    p.perform(Bip.request({ method: "servers.stop", id, force }));
  }

  function fileMenu(file: FileRef, at?: { x: number; y: number }) {
    const { id, path, available } = file;
    p.perform(Menu.popup([
      { label: "Copy File", disabled: !available, onSelect: () => p.perform(Bip.request({ method: "shelf.copy", id })) },
      { label: "Copy Path", onSelect: () => p.perform(Bip.write(path, false)) },
      { label: "Show in Finder", disabled: !available, onSelect: () => p.perform(revealPath(path)) },
      { type: "separator" },
      { label: "Remove from Shelf", onSelect: () => p.perform(Bip.request({ method: "shelf.remove", id })) },
    ], at));
  }

  return <View class="flex-1 pb-3">
    <Scroll class="flex-1" contentClass="gap-1 px-3" fadingEdgeLength={16} testID="island-content" accessibilityLabel="Activity, Keep Awake, playback, volume, servers and files">
      <Each of={p.items} key={item => item.id}>{item => (
        <Button testID={`island-activity-${item().id}`} accessibilityLabel={`${item().title}, ${activityStatus(item())}`}
          role={item().agent ? "link" : "button"} accessibilityHint={item().agent ? "Open Amp thread" : null}
          disabled={!item().agent && (!item().when || Bip.find(item().when!)?.kind !== "Application")}
          tooltip={<Hint text={item().title} />} onPress={() => openActivity(item())}
          class={`min-h-8 flex-row items-center gap-2 px-2 py-1 ${feedback}`}>
          <Text class={`flex-1 ${label} line-clamp-2`}>{item().title}</Text>
          <If when={item().progress !== null}>
            <View class="w-[68px] h-1 rounded-full bg-on-blackout/35">
              <View class="h-1 rounded-full bg-on-blackout" style={{ width: 68 * (item().progress ?? 0) }} />
            </View>
          </If>
          <Text class={note} classList={{ "w-10 text-right tabular-nums": item().progress !== null }}>
            {item().agent ? `Amp · ${activityStatus(item())}` : activityStatus(item())}
          </Text>
        </Button>
      )}</Each>
      <PowerControls perform={p.perform} />
      <If when={p.track}>{track => <View class="flex-row items-center">
        <Button class={`flex-1 h-12 flex-row items-center gap-2 px-2 ${feedback}`} testID="island-media-open"
          tooltip={<Hint text={`${track().title || track().app} · ${track().artist || track().app}`} />}
          accessibilityLabel={`Open ${track().app}: ${track().title}`} onPress={() => p.media("open")}>
          <If when={track().artwork}>{src => <Image src={src()} class="size-9 rounded-lg" />}</If>
          <View class="flex-1">
            <Text class={label}>{track().title || track().app}</Text>
            <Text class={note}>{track().artist || track().app}</Text>
          </View>
        </Button>
        <Each of={["previous", track().playing ? "pause" : "play", "next"]}>{action => (
          <Button class={`p-2 ${feedback}`} testID={`island-media-${action()}`} accessibilityLabel={action()}
            onPress={() => p.media(action())}><Text class={label}>{action() === "previous" ? "Prev" : action()[0].toUpperCase() + action().slice(1)}</Text></Button>
        )}</Each>
      </View>}</If>
      <Each of={p.providers} key={entry => entry.id}>{entry => <Button testID={`island-${entry().id}`}
        accessibilityLabel={`Open ${entry().name} usage`} class={`p-2 gap-1 ${feedback}`}
        onPress={() => { if (p.usageEnabled()) p.perform(Bip.provider(entry().id)); }}>
        <If when={entry().limits.error() || !entry().limits()?.length} else={
          <Each of={entry().limits()} key={limit => limit.name}>{limit => <View class="flex-row items-center gap-2">
            <Text class={`flex-1 ${label}`}>{`${entry().name} · ${limit().name}`}</Text>
            <Text class={label}>{`${limit().used}%`}</Text>
            <Text class={note}>{`${limit().reset ? "Resets " : ""}${resetTime(limit().reset)}`}</Text>
          </View>}</Each>
        }><Text class={note}>{`${entry().name} · ${entry().limits.loading() ? "Checking…" : "Usage unavailable"}`}</Text></If>
      </Button>}</Each>
      <Each of={profile()?.values.island?.widgets ?? []}>{id => (
        <View class="h-16 rounded-lg bg-veil overflow-hidden">
          <ExtensionSurface command={`island:${id()}`} class="flex-1" />
        </View>
      )}</Each>
      <AudioLevels />
      <Text class={`px-2 pt-2 ${note}`}>Dev servers</Text>
      <If when={!servers()?.length && !servers.error()}>
        <Text class={`px-2 py-1 ${label}`}>{servers.loading() ? "Checking…" : "No servers running"}</Text>
      </If>
      <Each of={servers()} key={row => row.id}>{row => (
        <View class="flex-row items-center gap-1" onContextMenu={e => {
          const { id, name } = row();
          p.perform(Menu.popup([{ label: `Force Stop ${name}…`, onSelect: () => stop(id, true) }], e.pagePosition));
        }}>
          <Button testID={`server-${row().id}`} accessibilityLabel={`${row().name}, ${row().url ?? row().pid}`}
            tooltip={<Hint text={`${row().name} · ${row().url ?? `PID ${row().pid}`}`} />}
            disabled={!row().url} class={`flex-1 h-8 flex-row items-center gap-2 px-2 ${feedback}`}
            onPress={() => p.perform(Bip.request({ method: "servers.open", id: row().id }))}>
            <Text class={`flex-1 ${label}`}>{row().name}</Text>
            <Text class={note}>{row().port ? `:${row().port}` : `PID ${row().pid}`}</Text>
          </Button>
          <If when={row().url}>{url => (
            <Button testID={`copy-${row().id}`} accessibilityLabel={`Copy ${url()}`} class={`p-2 ${feedback}`}
              onPress={() => p.perform(Bip.write(url(), false))}><Text class={label}>Copy</Text></Button>
          )}</If>
          <Button testID={`stop-${row().id}`} accessibilityLabel={`Stop ${row().name}`} class={`p-2 ${feedback}`}
            onPress={() => stop(row().id)}><Text class={label}>Stop…</Text></Button>
        </View>
      )}</Each>
      <Text class={`px-2 pt-2 ${note}`}>File shelf</Text>
      <If when={!shelf()?.length && !shelf.error()}><Text class={`px-2 py-1 ${label}`}>Drop files here to keep them handy</Text></If>
      <Each of={shelf()} key={file => file.id}>{file => (
        <View class="flex-row items-center" onContextMenu={e => fileMenu(file(), e.pagePosition)}>
          <Button class={`flex-1 h-8 flex-row items-center gap-2 px-2 ${feedback}`} testID={`shelf-${file().id}`}
            tooltip={<Hint text={file().path} />} accessibilityLabel={file().path} disabled={!file().available} onPress={() => p.perform(revealPath(file().path))}>
            <Text class={`flex-1 ${label}`} style={{ textOverflow: "ellipsis-middle" }}>{file().name}</Text>
            <If when={!file().available}><Text class={note}>Unavailable</Text></If>
          </Button>
          <Button class={`p-2 ${feedback}`} testID={`shelf-remove-${file().id}`} accessibilityLabel={`Remove ${file().name} from shelf`}
            onPress={() => p.perform(Bip.request({ method: "shelf.remove", id: file().id }))}><Text class={label}>Remove</Text></Button>
        </View>
      )}</Each>
    </Scroll>
    <If when={String(p.message || servers.error() || shelf.error() || "")}>{error => (
      <Text class={`px-5 line-clamp-2 ${warning}`} tooltip={<Hint text={error()} />}>{error()}</Text>
    )}</If>
    <View class="flex-row items-center gap-2 px-3 pt-2">
      <Scroll horizontal scrollbar={false} fadingEdgeLength={24} class="flex-1 h-9" contentClass="flex-row gap-0.5" testID="island-favorites" accessibilityLabel="Favorite apps">
        <Each of={favorites} key={app => app.id}>{app => <Favorite id={app().id} name={app().label} press={() => launch(app().id)} />}</Each>
      </Scroll>
      <Button testID="island-settings" accessibilityLabel="Island settings" class={`p-2 ${feedback}`} onPress={settings}>
        <Text class={label}>Settings</Text>
      </Button>
    </View>
  </View>;
}
