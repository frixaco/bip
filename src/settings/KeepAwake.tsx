import { Notifications, Text, View, cleanup, resource, signal, type InputRef, type JSX } from "nsh";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { power, runPower } from "../state/power";
import { message, profile, save } from "../state/profile";
import { Choices, Control, Field, Option, Toggle } from "../ui/Controls";

const prefs = () => profile()?.values.keep_awake;
const note = (key: string, hint?: string) => [hint, profile()?.sources?.[`keep_awake.${key}`]].filter(Boolean).join(" · ");
const open = (id: string) => Bip.provider(id).catch(e => message.set(String(e)));
const defaults = {
  display_may_sleep: true, start_at_launch: false, pause_while_locked: false,
  start_on_power: true, start_on_external_display: true,
  lid_closed: true, display_off_when_lid_closed: true, stop_when_hot: true,
};

function Preference(p: { name: keyof typeof defaults; title: string; hint?: string; children?: JSX.Element }) {
  return <Option title={p.title} note={note(p.name, p.hint)}>
    {p.children}
    <Toggle id={`power-${p.name}`} label={p.title} checked={prefs()?.[p.name] ?? defaults[p.name]}
      set={v => save("keep_awake", p.name, v)} />
  </Option>;
}

function Session() {
  const busy = signal(false);
  const error = signal("");
  const until = signal("");
  const tried = signal(false);
  const invalid = () => tried() && !/^([01]\d|2[0-3]):[0-5]\d$/.test(until().trim());
  let clock: InputRef | undefined;
  async function run(action: string, value?: string) {
    if (busy()) return;
    busy.set(true);
    tried.set(false);
    error.set("");
    try { await runPower(action, value); }
    catch (e) { error.set(String(e)); }
    finally { busy.set(false); }
  }
  function startUntil() {
    tried.set(true);
    if (invalid()) return clock?.focus();
    return run("start", until().trim());
  }
  const detail = () => !power().active ? "Choose a duration or an end time." :
    [power().source !== power().label && power().source, power().lid && "Lid may close"].filter(Boolean).join(" · ");
  return <View>
    <Option title={power().paused ? "Paused" : power().label} note={detail()}>
      <If when={power().active}>
        <If when={power().remaining !== null}>
          <Each of={["15m", "30m", "1h"]}>{time =>
            <Control id={`power-extend-${time()}`} label={`+${time()}`} disabled={busy()} press={() => run("extend", time())} />}
          </Each>
        </If>
        <Control id="power-stop" label="Stop" disabled={busy()} press={() => run("stop")} />
      </If>
    </Option>
    <If when={error() || power().warning}>
      <View class="flex-row items-center gap-2 pt-2">
        <Text class="flex-1 text-[12px] text-destructive">{error() || power().warning}</Text>
        <Control id="power-status" label="Check Again" disabled={busy()} press={() => run("status")} />
      </View>
    </If>
    <View class="flex-row gap-1 pt-3">
      <Each of={["15m", "30m", "1h", "2h", "4h", "8h"]}>{time =>
        <Control id={`power-start-${time()}`} label={time()} disabled={busy()} press={() => run("start", time())} />}
      </Each>
      <Control id="power-start" label="Until stopped" disabled={busy()} press={() => run("start")} />
    </View>
    <Option title="Until a time" note="A time that has passed means tomorrow.">
      <View class="w-20 flex-row">
        <Field id="power-until" label="HH:MM" value={until()} set={until.set} invalid={invalid()} inputRef={ref => clock = ref} submit={startUntil} />
      </View>
      <Control id="power-start-until" label="Start" disabled={busy()} press={startUntil} />
    </Option>
    <If when={invalid()}><Text class="text-[12px] text-destructive">Enter a 24-hour time, like 18:30.</Text></If>
  </View>;
}

function Steps(p: { id: string; title: string; value: number; max: number; unit: string; set: (n: number) => Promise<void> }) {
  const saving = signal(false);
  async function step(delta: number) {
    if (saving()) return;
    saving.set(true);
    await p.set(Math.max(0, Math.min(p.max, p.value + delta)));
    saving.set(false);
  }
  return <Option title={p.title} note={note(p.id)}>
    <Control id={`power-${p.id}-less`} label="−" subject={p.title} disabled={saving() || p.value <= 0} press={() => step(-5)} />
    <Text class="w-12 text-center text-[13px] tabular-nums text-foreground">{p.value === 0 && p.unit === "%" ? "Off" : `${p.value}${p.unit}`}</Text>
    <Control id={`power-${p.id}-more`} label="+" subject={p.title} disabled={saving() || p.value >= p.max} press={() => step(5)} />
  </Option>;
}

function AppCondition() {
  const draft = signal("");
  const saving = signal(false);
  const apps = () => prefs()?.start_with_apps ?? [];
  const duplicate = () => apps().includes(draft().trim());
  async function update(next: string[]) {
    if (saving()) return;
    saving.set(true);
    await save("keep_awake", "start_with_apps", next);
    saving.set(false);
  }
  async function add() {
    const id = draft().trim();
    if (!id || saving() || duplicate()) return;
    await update([...apps(), id]);
    if (draft().trim() === id && apps().includes(id)) draft.set("");
  }
  return <View>
    <View class="flex-row items-end gap-2 py-3">
      <Field id="power-app" label={note("start_with_apps", "While any listed app is open")} example="Bundle ID, e.g. com.apple.Terminal"
        value={draft()} set={draft.set} invalid={duplicate()} submit={add} />
      <Control id="power-add-app" label="Add" disabled={saving() || !draft().trim() || duplicate()} press={add} />
    </View>
    <If when={duplicate()}><Text class="text-[12px] text-muted-foreground">Already in the app list.</Text></If>
    <Each of={[...new Set(apps())]}>{id =>
      <Option title={id()} path>
        <Control id={`power-remove-${id()}`} label="Remove" subject={id()} disabled={saving()} press={() => update(apps().filter(v => v !== id()))} />
      </Option>}
    </Each>
  </View>;
}

export function KeepAwake() {
  const win = currentWindow();
  let disposed = false;
  cleanup(() => { disposed = true; });
  const display = resource(async () => await Bip.request({ method: "power.display" }) as string | null);
  const alerts = resource(() => Notifications.permission());
  cleanup(win.on("focusChange", ({ focused }) => {
    if (focused) { display.refetch(); alerts.refetch(); }
  }));
  async function requestAlerts() {
    try { await Notifications.requestPermission(); alerts.refetch(); }
    catch (e) { message.set(String(e)); }
  }
  const authorizing = signal(false);
  const setupError = signal("");
  const lid = () => prefs()?.lid_closed ?? defaults.lid_closed;
  function lidHint() {
    if (!power().lidReady) return "Inactive until an administrator lets Bip disable and restore sleep.";
    if (power().withheld) return "Off after an interruption. Enable again or start a session.";
    if (lid()) return power().lid ? "Active now" : "Applies to manual and automatic sessions.";
  }
  async function setup() {
    if (authorizing()) return;
    authorizing.set(true);
    setupError.set("");
    try {
      await runPower("setup");
      if (!lid()) await save("keep_awake", "lid_closed", true);
    }
    catch (e) {
      setupError.set(String(e));
      if (!power().lidReady && lid()) await save("keep_awake", "lid_closed", false);
    }
    finally {
      authorizing.set(false);
      // macOS can return to the previous app when the administrator prompt closes.
      if (!disposed && win.state()?.visible) win.focus();
    }
  }
  const denied = signal(false);
  function movePointer(enabled: boolean) {
    if (enabled && !power().accessibility) return denied.set(true);
    return save("keep_awake", "move_pointer", enabled);
  }
  return <View>
    <Session />
    <Preference name="display_may_sleep" title="Allow the display to sleep" hint={display() ?? undefined}>
      <If when={display()}><Control id="power-lock-screen" label="Lock Screen…" press={() => open("lock-screen")} /></If>
    </Preference>
    <If when={display.error()}><Text class="text-[12px] text-destructive">{String(display.error())}</Text></If>
    <Steps id="stop_at_battery" title="Stop at battery level" value={prefs()?.stop_at_battery ?? 20} max={100} unit="%"
      set={n => save("keep_awake", "stop_at_battery", n)} />
    <Preference name="pause_while_locked" title="Pause while locked" />
    <Preference name="start_at_launch" title="Start a session when Bip opens" />
    <If when={alerts() === "default" || alerts() === "denied"}>
      <Option title="Session notifications" note={alerts() === "denied" ? "Allow Bip in System Settings → Notifications." : "Get notified when your timer ends or a safety limit stops a session."}>
        <If when={alerts() === "default"}>
          <Control id="power-alerts" label="Allow…" press={requestAlerts} />
        </If>
      </Option>
    </If>

    <Option title="Start automatically" note={note("match", "Match the enabled conditions below.")}>
      <Choices id="power-match" options={{ any: "Any", all: "All" }} value={prefs()?.match ?? "any"} set={v => save("keep_awake", "match", v)} />
    </Option>
    <Preference name="start_on_power" title="When connected to power" />
    <Steps id="unplug_delay" title="Delay after unplugging" value={parseInt(prefs()?.unplug_delay ?? "0s")} max={60} unit="s"
      set={n => save("keep_awake", "unplug_delay", `${n}s`)} />
    <Preference name="start_on_external_display" title="When an external display is connected" />
    <AppCondition />

    <Option title="Keep awake with the lid closed" note={note("lid_closed", lidHint())}>
      <If when={power().lidReady && !power().withheld} else={
        <Control id="power-setup" label={power().lidReady ? "Enable Again…" : "Set Up…"} disabled={authorizing()} press={setup} />
      }>
        <Toggle id="power-lid_closed" label="Keep awake with the lid closed" checked={lid()}
          set={v => save("keep_awake", "lid_closed", v)} />
      </If>
    </Option>
    <If when={setupError()}><Text class="text-[12px] text-destructive">{setupError()}</Text></If>
    <Preference name="display_off_when_lid_closed" title="Turn off the built-in display when the lid closes" />
    <Preference name="stop_when_hot" title="Stop if the Mac gets hot with the lid closed" />
    <Option title="Move the pointer slightly" note={note("move_pointer", power().accessibility ? undefined : "Requires Accessibility access.")}>
      <If when={!power().accessibility}>
        <Control id="power-access" label="Open Settings" press={() => open("accessibility")} />
        <Control id="power-check-access" label="Check Again" press={() => runPower("status").catch(e => message.set(String(e)))} />
      </If>
      <Toggle id="power-move_pointer" label="Move the pointer slightly" checked={!!prefs()?.move_pointer} set={movePointer} />
    </Option>
    <If when={denied() && !power().accessibility}>
      <Text class="text-[12px] text-destructive">Allow Bip in Accessibility settings, then try again.</Text>
    </If>
    <Option title="Pointer interval" note={note("pointer_interval")}>
      <Choices id="power-interval" options={{ "1m": "1m", "2m": "2m", "5m": "5m", "10m": "10m", "15m": "15m" }}
        value={prefs()?.pointer_interval ?? "5m"} set={v => save("keep_awake", "pointer_interval", v)} />
    </Option>
  </View>;
}
