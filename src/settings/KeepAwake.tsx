import { Notifications, Text, View, cleanup, computed, resource, signal, type InputRef, type JSX } from "nsh";
import { Button } from "nsh/base";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { power, runPower } from "../state/power";
import { capabilities, configPathFor, message, parseDurationMs, profile, save } from "../state/profile";
import { Choices, Control, Field, IconButton, Option, Toggle } from "../ui/Controls";

export function parseUnplugDelaySeconds(value: string | undefined): number {
  const ms = parseDurationMs(value, 0);
  return Math.max(0, Math.round(ms / 1000));
}
import { cardSurface } from "../ui/tokens";
import { Accessibility } from "./Accessibility";

const prefs = () => profile()?.values.keep_awake;
const open = (id: string) => Bip.provider(id).catch(e => message.set(String(e)));

const overridePath = (key: string) => {
  const src = profile()?.sources?.[`keep_awake.${key}`];
  return src && src !== "config.toml" ? configPathFor(src) : undefined;
};

const lidConfigPath = () => {
  const src = profile()?.sources?.["keep_awake.lid_closed"];
  if (src && src.startsWith("hosts/")) return configPathFor(src);
  return configPathFor("hosts/<hostname>.toml");
};

const defaults = {
  display_may_sleep: true, start_at_launch: false, pause_while_locked: false,
  start_on_power: true, start_on_external_display: true,
  lid_closed: true, display_off_when_lid_closed: true, stop_when_hot: true,
};

function Preference(p: {
  name: keyof typeof defaults;
  title: string;
  hint?: string;
  configPath?: string;
  last?: boolean;
  children?: JSX.Element;
}) {
  return (
    <Option title={p.title} note={p.hint} configPath={p.configPath ?? overridePath(p.name)} last={p.last}>
      {p.children}
      <Toggle
        id={`power-${p.name}`}
        label={p.title}
        checked={prefs()?.[p.name] ?? defaults[p.name]}
        set={v => save("keep_awake", p.name, v)}
      />
    </Option>
  );
}

function DurationChip(p: { id: string; label: string; active?: boolean; disabled?: boolean; press: () => void }) {
  return (
    <Button
      testID={p.id}
      accessibilityLabel={p.label === "∞" ? "Keep awake until stopped" : p.label}
      selected={p.active}
      disabled={p.disabled}
      onPress={p.press}
      class={`min-w-10 h-7 px-2.5 rounded-[8px] border items-center justify-center active:bg-muted focus-visible:border-ring disabled:opacity-50 ${
        p.active
          ? "bg-primary-soft border-primary-border"
          : "bg-secondary border-divider hover:bg-accent"
      }`}
    >
      <Text class={`text-[12px] tabular-nums ${p.active ? "text-primary font-medium" : "text-foreground"}`}>
        {p.label}
      </Text>
    </Button>
  );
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

  // Never display a contradictory countdown when automatic/indefinite mode is active.
  const statusSuffix = () => {
    const state = power();
    if (!state.active) return "";
    if (state.paused) {
      if (state.remaining !== null) return state.label;
      return state.source && state.source !== "Manual" ? state.source : "";
    }
    if (state.remaining !== null) return state.label;
    return state.source && state.source !== "Manual" ? state.source : "Until stopped";
  };

  const detail = () => {
    const state = power();
    if (!state.active) return "";
    return [
      state.remaining !== null && state.source && state.source !== "Manual" && state.source !== state.label && state.source,
      state.lid && "Lid may close",
    ].filter(Boolean).join(" · ");
  };

  return (
    <View testID="power-session-card" class={`${cardSurface} px-4 py-3.5 gap-3`}>
      <View class="flex-row items-center justify-between gap-2">
        <View class="flex-1 gap-0.5">
          <View class="flex-row items-center gap-2">
            <Text testID="power-session-heading" class="text-[13px] font-medium text-foreground">
              {power().active ? (power().paused ? "Session paused" : "Session active") : "Start a session"}
            </Text>
            <If when={power().active && statusSuffix()}>
              <Text testID="power-session-duration" class="text-[13px] font-medium tabular-nums text-primary">
                {statusSuffix()}
              </Text>
            </If>
          </View>
          <If when={detail()}>
            <Text class="text-[12px] text-muted-foreground">{detail()}</Text>
          </If>
        </View>
        <If when={power().active}>
          <Control id="power-stop" label="Stop" disabled={busy()} press={() => run("stop")} />
        </If>
      </View>

      <View class="flex-row items-center justify-between gap-2">
        <View class="flex-row flex-wrap items-center gap-1.5">
          <Each of={["15m", "30m", "1h", "2h", "4h", "8h"]}>
            {time => (
              <DurationChip
                id={`power-start-${time()}`}
                label={time()}
                disabled={busy()}
                press={() => run("start", time())}
              />
            )}
          </Each>
          <DurationChip
            id="power-start"
            label="∞"
            active={power().active && power().remaining === null && !power().paused}
            disabled={busy()}
            press={() => run("start")}
          />
        </View>
        <If when={power().active && power().remaining !== null}>
          <View class="flex-row items-center gap-1">
            <Each of={["15m", "30m", "1h"]}>
              {time => (
                <Control
                  id={`power-extend-${time()}`}
                  label={`+${time()}`}
                  disabled={busy()}
                  press={() => run("extend", time())}
                />
              )}
            </Each>
          </View>
        </If>
      </View>

      <If when={error() || power().warning}>
        <View class="flex-row items-center gap-2 pt-1 border-t border-divider">
          <Text class="flex-1 text-[12px] text-destructive">{error() || power().warning}</Text>
          <Control id="power-status" label="Check Again" disabled={busy()} press={() => run("status")} />
        </View>
      </If>

      <View class="flex-row items-center justify-between gap-2 pt-2 border-t border-divider">
        <View class="flex-1 gap-0.5">
          <Text class="text-[13px] text-foreground">End time</Text>
          <Text class="text-[12px] text-muted-foreground">If the time has passed, the session ends tomorrow.</Text>
        </View>
        <View class="w-20 flex-row">
          <Field
            id="power-until"
            label="HH:MM"
            value={until()}
            set={until.set}
            invalid={invalid()}
            inputRef={ref => { clock = ref; }}
            submit={startUntil}
          />
        </View>
        <Control id="power-start-until" label="Start" disabled={busy()} press={startUntil} />
      </View>
      <If when={invalid()}>
        <Text class="text-[12px] text-destructive">Enter a 24-hour time, like 18:30.</Text>
      </If>
    </View>
  );
}

function Steps(p: { id: string; title: string; note?: string; value: number; max: number; unit: string; set: (n: number) => Promise<unknown> }) {
  const saving = signal(false);
  async function step(delta: number) {
    if (saving()) return;
    saving.set(true);
    await p.set(Math.max(0, Math.min(p.max, p.value + delta)));
    saving.set(false);
  }
  return (
    <Option title={p.title} note={p.note} configPath={overridePath(p.id)}>
      <View class="flex-row items-center rounded-[8px] bg-secondary border border-divider">
        <IconButton id={`power-${p.id}-less`} icon="minus" label={`Decrease ${p.title}`} disabled={saving() || p.value <= 0} press={() => step(-5)} />
        <Text class="w-12 text-center text-[13px] tabular-nums text-foreground">
          {p.value === 0 && p.unit === "%" ? "Off" : `${p.value}${p.unit}`}
        </Text>
        <IconButton id={`power-${p.id}-more`} icon="plus" label={`Increase ${p.title}`} disabled={saving() || p.value >= p.max} press={() => step(5)} />
      </View>
    </Option>
  );
}

function AppCondition() {
  const draft = signal("");
  const saving = signal(false);
  const apps = () => prefs()?.start_with_apps ?? [];
  const listed = computed(() => [...new Set(apps())]);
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
  return (
    <View>
      <View class="flex-row items-end gap-2 py-3">
        <Field
          id="power-app"
          label="While any listed app is open"
          example="App name or bundle ID"
          value={draft()}
          set={draft.set}
          invalid={duplicate()}
          submit={add}
        />
        <Control id="power-add-app" label="Add" disabled={saving() || !draft().trim() || duplicate()} press={add} />
      </View>
      <If when={duplicate()}>
        <Text class="pb-1 text-[12px] text-muted-foreground">Already in the app list.</Text>
      </If>
      <Each of={listed()}>
        {(id, index) => (
          <Option title={id()} path last={index() === listed().length - 1}>
            <Control
              id={`power-remove-${id()}`}
              label="Remove"
              subject={id()}
              disabled={saving()}
              press={() => update(apps().filter(v => v !== id()))}
            />
          </Option>
        )}
      </Each>
    </View>
  );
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
    return "Restores sleep on crash · stops if Mac runs hot";
  }
  async function setup() {
    if (authorizing()) return;
    authorizing.set(true);
    setupError.set("");
    try {
      await runPower("setup");
      if (!lid()) {
        const ok = await save("keep_awake", "lid_closed", true);
        if (!ok) setupError.set(message() || "Could not save closed-lid preference.");
      }
    }
    catch (e) {
      setupError.set(String(e));
      if (!power().lidReady && lid()) {
        const ok = await save("keep_awake", "lid_closed", false);
        if (!ok) setupError.set(message() || String(e));
      }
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

  return (
    <View class="gap-3.5">
      <Session />

      <View class={`${cardSurface} px-4 py-1`}>
        <Preference name="display_may_sleep" title="Allow the display to sleep" last={!capabilities().supportsLidSetup && !capabilities().supportsThermalGuard} />
        <If when={display()}>
          {notice => (
            <View class="my-1.5 rounded-[9px] bg-primary-soft border border-primary-border px-3 py-2 flex-row items-center justify-between gap-2">
              <Text class="flex-1 text-[12px] text-secondary-foreground">{notice()}</Text>
              <Button
                testID="power-lock-screen"
                accessibilityLabel="Display & Power settings"
                onPress={() => open("lock-screen")}
                class="px-2 py-0.5 rounded-[6px] hover:bg-accent focus-visible:bg-accent"
              >
                <Text class="text-[12px] font-medium text-primary">Display & Power ›</Text>
              </Button>
            </View>
          )}
        </If>
        <If when={display.error()}>
          <Text class="py-1 text-[12px] text-destructive">{String(display.error())}</Text>
        </If>

        <If when={capabilities().supportsLidSetup}>
          <Option
            title="Keep awake with the lid closed"
            note={lidHint()}
            configPath={lidConfigPath()}
          >
            <If
              when={power().lidReady && !power().withheld}
              else={
                <Control
                  id="power-setup"
                  label={power().lidReady ? "Enable Again…" : "Set Up…"}
                  disabled={authorizing()}
                  press={setup}
                />
              }
            >
              <Toggle
                id="power-lid_closed"
                label="Keep awake with the lid closed"
                checked={lid()}
                set={v => save("keep_awake", "lid_closed", v)}
              />
            </If>
          </Option>
          <If when={setupError()}>
            <Text class="py-1 text-[12px] text-destructive">{setupError()}</Text>
          </If>
          <Preference
            name="display_off_when_lid_closed"
            title="Turn off the built-in display when the lid closes"
            hint="External displays stay on."
            last={!capabilities().supportsThermalGuard}
          />
        </If>
        <If when={capabilities().supportsThermalGuard}>
          <Preference
            name="stop_when_hot"
            title="Stop if the Mac gets hot with the lid closed"
            last
          />
        </If>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Option title="Start automatically" note="Match the enabled conditions below." configPath={overridePath("match")}>
          <Choices
            id="power-match"
            options={{ any: "Any", all: "All" }}
            value={prefs()?.match ?? "any"}
            set={v => save("keep_awake", "match", v)}
          />
        </Option>
        <Preference name="start_on_power" title="When connected to power" />
        <Steps
          id="unplug_delay"
          title="Delay after unplugging"
          value={parseUnplugDelaySeconds(prefs()?.unplug_delay)}
          max={Math.max(60, parseUnplugDelaySeconds(prefs()?.unplug_delay))}
          unit="s"
          set={n => save("keep_awake", "unplug_delay", `${n}s`)}
        />
        <Preference name="start_on_external_display" title="When an external display is connected" />
        <AppCondition />
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Steps
          id="stop_at_battery"
          title="Stop at battery level"
          note="Set to 0% to turn off the battery limit."
          value={prefs()?.stop_at_battery ?? 20}
          max={100}
          unit="%"
          set={n => save("keep_awake", "stop_at_battery", n)}
        />
        <Preference name="pause_while_locked" title="Pause while locked" />
        <Preference name="start_at_launch" title="Start a session when Bip opens" last={alerts() !== "default" && alerts() !== "denied"} />
        <If when={alerts() === "default" || alerts() === "denied"}>
          <Option
            title="Session notifications"
            note={alerts() === "denied"
              ? `Allow Bip in ${capabilities().settingsAppName} → Notifications.`
              : "Get notified when your timer ends or a safety limit stops a session."}
            last
          >
            <If when={alerts() === "default"}>
              <Control id="power-alerts" label="Allow…" press={requestAlerts} />
            </If>
          </Option>
        </If>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Move the pointer slightly"
          note={power().accessibility ? undefined : "Requires Accessibility access."}
          configPath={overridePath("move_pointer")}
        >
          <Toggle
            id="power-move_pointer"
            label="Move the pointer slightly"
            checked={!!prefs()?.move_pointer}
            set={movePointer}
          />
        </Option>
        <If when={denied() && !power().accessibility && capabilities().supportsAccessibilityPrompt}>
          <View class="py-2">
            <Accessibility id="power-access" onGrant={() => runPower("status")} />
          </View>
        </If>
        <Option title="Pointer interval" configPath={overridePath("pointer_interval")} last>
          <Choices
            id="power-interval"
            options={{ "1m": "1m", "2m": "2m", "5m": "5m", "10m": "10m", "15m": "15m" }}
            value={prefs()?.pointer_interval ?? "5m"}
            set={v => save("keep_awake", "pointer_interval", v)}
          />
        </Option>
      </View>
    </View>
  );
}
