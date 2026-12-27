import { List, Text, View, batch, cleanup, computed, effect, keymap, signal, untracked } from "nsh";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import type { AudioAction as Action, AudioApp, AudioDraft as Draft, AudioSnapshot } from "../../state/audio";
import { capabilities, profile } from "../../state/profile";
import {
  BackButton,
  Control,
  DialogBox,
  Dropdown,
  HelpButton,
  Icon,
  IconButton,
  LensStrip,
  Toast,
  VolumeSlider,
  type DropdownOption,
  type IconName,
  type IconTone,
  type LensId,
  type ShortcutHint,
} from "../../ui";
import { cardSurface, searchBar } from "../../ui/tokens";

type MixerApp = AudioApp & {
  bundle?: string;
  excluded?: boolean;
  optInAvailable?: boolean;
};

type MixerSnapshot = Omit<AudioSnapshot, "apps"> & {
  apps: MixerApp[];
};

const MIXER_SHORTCUTS: readonly ShortcutHint[] = [
  { label: "Adjust focused slider", keys: "← / →" },
  { label: "Move between controls", keys: "Tab" },
  { label: "Back", keys: "Esc" },
];

export function speakerIcon(muted: boolean | null, value: number | null, allowBoost: boolean): { name: IconName; tone: IconTone } {
  if (muted) return { name: "volume-mute", tone: "destructive" };
  if (value !== null && value <= 0) return { name: "volume-mute", tone: "muted" };
  if (allowBoost && (value ?? 0) > 100) return { name: "volume-boost", tone: "primary" };
  return { name: "volume", tone: "secondary" };
}

function LevelRow(p: {
  id: string;
  name: string;
  master?: boolean;
  volume: number | null;
  muted: boolean | null;
  canAdjust: boolean;
  canMute: boolean;
  busy: boolean;
  draft?: Draft;
  tapped?: boolean;
  preview: (draft?: Draft) => void;
  send: (action: Action, id: string, value: number) => void;
}) {
  const key = () => p.master ? `output-${p.id}` : `app-${p.id}`;
  const editing = () => p.draft?.key === key();
  const value = () => editing() ? p.draft!.value : p.volume;
  const maxVolume = () => (p.master ? 100 : capabilities().audioMaxVolume);
  const iconState = () => speakerIcon(p.muted, value(), !p.master && maxVolume() > 100);
  const toggleLabel = () => `${p.muted ? "Unmute" : "Mute"} ${p.name}`;

  return (
    <View class="flex-1 flex-row items-center gap-3">
      <If
        when={p.muted !== null && (!p.master || p.canMute)}
        else={
          <View class="size-7 items-center justify-center">
            <Icon name={iconState().name} size={15} tone="muted" />
          </View>
        }
      >
        <IconButton
          id={`mixer-mute-${key()}`}
          icon={iconState().name}
          tone={iconState().tone}
          label={toggleLabel()}
          selected={!!p.muted}
          disabled={p.busy || !p.canMute}
          press={() => p.send(p.master ? "mute" : "app-mute", p.id, p.muted ? 0 : 1)}
        />
      </If>

      <Text
        style={{ textOverflow: "ellipsis-middle" }}
        class={`w-32 line-clamp-1 text-[13px] ${p.master ? "font-medium text-foreground" : "text-foreground"}`}
      >
        {p.name}
      </Text>

      <If
        when={p.volume !== null && (!p.master || p.canAdjust)}
        else={
          <Text class="flex-1 text-[12px] text-muted-foreground">
            {p.volume === null ? "Volume unavailable" : `${p.volume}% · Read-only`}
          </Text>
        }
      >
        <VolumeSlider
          id={`mixer-volume-${key()}`}
          label={`${p.name} volume`}
          value={value() ?? 0}
          min={0}
          max={maxVolume()}
          step={1}
          muted={!!p.muted}
          disabled={!p.canAdjust || (p.busy && !editing())}
          set={next => {
            if (!p.busy) p.preview({ key: key(), value: next });
          }}
          onEnd={next => {
            if (p.busy || !editing()) return;
            if (next === p.volume) return p.preview();
            p.send(p.master ? "volume" : "app-volume", p.id, next);
          }}
        />
      </If>

      <If when={!p.master}>
        <View class="w-7 items-center justify-center">
          <If when={p.tapped}>
            <IconButton
              id={`mixer-reset-${p.id}`}
              icon="refresh"
              size={13}
              tone="muted"
              label={`Reset ${p.name} volume`}
              disabled={p.busy}
              press={() => p.send("reset", p.id, 0)}
            />
          </If>
        </View>
      </If>
    </View>
  );
}

export function Mixer(p: { back: () => void; selectLens?: (lens: LensId) => void }) {
  const win = currentWindow();
  const visible = computed(() => win.state()?.visible !== false);
  const snapshot = signal<MixerSnapshot>();
  const draft = signal<Draft>();
  const busy = signal(false);
  const error = signal("");
  const readError = signal("");
  const blocked = () => busy() || !!readError();
  const retrying = signal(false);
  const optInTarget = signal<MixerApp | null>(null);
  const helpOpen = signal(false);
  let disposed = false;
  let refreshing = false;
  let revision = 0;
  cleanup(() => { disposed = true; });

  async function refresh(manual = false) {
    if (busy() || draft() || optInTarget()) return;
    if (manual) retrying.set(true);
    if (refreshing) return;
    refreshing = true;
    const before = revision;
    try {
      const next = await Bip.audio("snapshot", "", 0) as MixerSnapshot;
      if (disposed || before !== revision || draft() || optInTarget()) return;
      snapshot.set(next);
      readError.set("");
      if (retrying()) error.set("");
    } catch (e) {
      if (!disposed && before === revision && !draft() && !optInTarget()) readError.set(String(e));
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
      const next = await Bip.audio(action, id, value) as MixerSnapshot;
      if (!disposed) {
        snapshot.set(next);
        readError.set("");
      }
    } catch (e) {
      if (!disposed) error.set(String(e));
    } finally {
      if (!disposed) {
        batch(() => {
          draft.set(undefined);
          busy.set(false);
        });
      }
    }
  }

  async function confirmOptIn(app: MixerApp) {
    const bundle = app.bundle?.trim();
    optInTarget.set(null);
    if (disposed || blocked() || !bundle) return;
    revision++;
    busy.set(true);
    error.set("");
    try {
      const current = profile();
      const existing = new Set<string>(current?.values.mixer?.allow_excluded ?? []);
      existing.add(bundle);
      const nextList = Array.from(existing);
      const updated = await Bip.edit("mixer", "allow_excluded", nextList) as
        | Partial<NonNullable<ReturnType<typeof profile>>>
        | undefined;
      if (disposed) return;
      if (updated && typeof updated === "object" && updated.values) {
        profile.set(
          current
            ? { ...current, ...updated, values: { ...current.values, ...updated.values } }
            : (updated as NonNullable<ReturnType<typeof profile>>),
        );
      } else if (current) {
        profile.set({
          ...current,
          values: { ...current.values, mixer: { ...current.values.mixer, allow_excluded: nextList } },
        });
      }
      const next = await Bip.audio("snapshot", "", 0) as MixerSnapshot;
      if (!disposed) {
        snapshot.set(next);
        readError.set("");
      }
    } catch (e) {
      if (!disposed) error.set(String(e));
    } finally {
      if (!disposed) busy.set(false);
    }
  }

  async function openPrivacy() {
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
    if (!optInTarget()) {
      keymap.bind("escape", () => {
        if (helpOpen()) helpOpen.set(false);
        else p.back();
      }, { when: "always" });
    }
  });

  const devices = computed<DropdownOption[]>(() =>
    snapshot()?.outputs.map(d => ({
      value: String(d.id),
      label: d.bluetooth ? `${d.name} · Bluetooth` : d.name,
    })) ?? [],
  );
  const selected = () => snapshot()?.selected?.toString() ?? null;
  const selectedDevice = computed(() => snapshot()?.outputs.find(d => d.id === snapshot()?.selected));
  const message = computed(() =>
    (readError() && snapshot() ? "Levels out of date. " : "") + (readError() || error()).replace(/^Error: /, ""),
  );

  return (
    <View class="flex-1" testID="mixer">
      <View testID="mixer-bar" class={searchBar} desktop={{ windowDrag: true }}>
        <If when={!p.selectLens}>
          <View desktop={{ windowDrag: false }}>
            <BackButton id="mixer-back" back={p.back} />
          </View>
        </If>
        <Icon testID="mixer-header-icon" name="volume" size={16} tone="primary" />
        <Text testID="mixer-header-title" role="header" class="flex-1 text-[16px] font-medium text-foreground">Volume Mixer</Text>
        <View desktop={{ windowDrag: false }}>
          <Dropdown
            id="mixer-output"
            label="Output device"
            options={devices()}
            value={selected()}
            disabled={blocked() || !devices().length}
            placeholder={devices().length ? "Choose output" : "No outputs"}
            set={value => { if (value !== selected()) void send("output", value, 0); }}
            class="min-w-[180px] max-w-[260px]"
          />
        </View>
      </View>
      <If when={p.selectLens}>
        {select => (
          <View testID="mixer-lens-container" desktop={{ windowDrag: true }}>
            <LensStrip active="mixer" select={select()} />
          </View>
        )}
      </If>

      <If when={message()}>
        <View class="px-4 pt-3">
          <Toast
            id="mixer-error"
            icon="alert"
            tone="destructive"
            message={message()}
            actionLabel={retrying() ? "Refreshing…" : "Refresh"}
            onAction={() => void refresh(true)}
          />
        </View>
      </If>

      <If
        when={snapshot()}
        else={
          <View class="flex-1 items-center justify-center">
            <Text accessibilityLiveRegion="polite" class="text-[13px] text-muted-foreground">
              {readError() ? "Audio unavailable" : "Loading audio…"}
            </Text>
          </View>
        }
      >
        {state => (
          <View class="flex-1 px-4 pt-3 pb-2 gap-3">
            <View testID="mixer-master" class={`${cardSurface} px-3.5 py-2.5 flex-row items-center`}>
              <LevelRow
                master
                id={selected() ?? "none"}
                name="Master"
                volume={state().volume}
                muted={state().muted}
                canAdjust={state().can_set_volume}
                canMute={state().can_mute}
                busy={blocked() || !selected()}
                draft={draft()}
                preview={draft.set}
                send={(action, id, val) => void send(action, id, val)}
              />
            </View>

            <If when={capabilities().audioMaxVolume > 100 && state().apps.some(app => !app.excluded)}>
              <View testID="mixer-scale" class="px-3.5 border border-transparent flex-row items-center gap-3">
                <View class="size-7" />
                <View class="w-32" />
                <View class="flex-1 flex-row items-center gap-2.5">
                  <View class="flex-1 flex-row items-center">
                    <View class="flex-1" />
                    <Text testID="mixer-scale-100" class="text-[10px] font-medium text-muted-foreground tabular-nums">100%</Text>
                    <View class="flex-1 items-end">
                      <Text
                        testID="mixer-scale-200"
                        class={`text-[10px] font-medium tabular-nums ${state().apps.some(app => !app.excluded && app.can_mix) ? "text-primary" : "text-muted-foreground"}`}
                      >
                        200%
                      </Text>
                    </View>
                  </View>
                  <View class="w-9" />
                </View>
                <View class="w-7" />
              </View>
            </If>

            <List
              testID="mixer-apps"
              accessibilityLabel="Audio applications"
              class="flex-1"
              contentClass="gap-1.5 pb-2"
              each={state().apps}
              keyExtractor={app => app.id}
              estimatedItemSize={54}
              empty={
                <View class="pt-14 px-6 gap-2.5 items-center">
                  <Text class="text-center text-[13px] font-medium text-foreground">
                    {state().warning || "No apps connected to audio"}
                  </Text>
                  <If when={state().warning?.includes("System Audio Recording")}>
                    <Control id="mixer-privacy" label="Audio Privacy…" press={() => void openPrivacy()} />
                  </If>
                  <If when={!selected()}>
                    <Text class="text-center text-[12px] text-muted-foreground">
                      {devices().length ? "Choose an output above." : "Connect speakers or headphones to adjust volume."}
                    </Text>
                  </If>
                  <If when={selectedDevice()?.bluetooth && !state().warning}>
                    <Text class="text-center text-[12px] text-muted-foreground">
                      Per-app mixing is disabled on Bluetooth outputs.
                    </Text>
                  </If>
                </View>
              }
            >
              {app => {
                const isOptIn = () => !!app().excluded && !!app().optInAvailable;
                const isHardExcluded = () => !!app().excluded && !app().optInAvailable;
                return (
                  <View testID={`mixer-row-${app().id}`} class={`${cardSurface} px-3.5 py-2.5 gap-1`}>
                    <If
                      when={isOptIn()}
                      else={
                        <If
                          when={isHardExcluded()}
                          else={
                            <>
                              <LevelRow
                                id={app().id}
                                name={app().name}
                                volume={app().volume}
                                muted={app().muted}
                                canAdjust={app().can_mix}
                                canMute={app().can_mix}
                                tapped={app().tapped}
                                busy={blocked()}
                                draft={draft()}
                                preview={draft.set}
                                send={(action, id, val) => void send(action, id, val)}
                              />
                              <If when={app().warning}>
                                <Text class="pl-10 text-[11px] text-muted-foreground">{app().warning}</Text>
                              </If>
                            </>
                          }
                        >
                          <View testID={`mixer-excluded-${app().id}`} class="flex-row items-center gap-3">
                            <View class="size-7 items-center justify-center">
                              <Icon name="volume-mute" size={15} tone="muted" />
                            </View>
                            <Text style={{ textOverflow: "ellipsis-middle" }} class="w-32 line-clamp-1 text-[13px] text-secondary-foreground">
                              {app().name}
                            </Text>
                            <Text class="flex-1 text-[11px] text-muted-foreground line-clamp-1">
                              {app().warning || "Not supported for mixing"}
                            </Text>
                          </View>
                        </If>
                      }
                    >
                      <View testID={`mixer-optin-${app().id}`} class="flex-row items-center gap-3">
                        <View class="size-7 items-center justify-center">
                          <Icon name="volume-mute" size={15} tone="muted" />
                        </View>
                        <Text style={{ textOverflow: "ellipsis-middle" }} class="w-32 line-clamp-1 text-[13px] text-foreground">
                          {app().name}
                        </Text>
                        <Text class="flex-1 text-[11px] text-muted-foreground line-clamp-1">
                          Excluded to protect call audio
                        </Text>
                        <Control
                          id={`mixer-enable-${app().id}`}
                          label="Enable Mixing"
                          subject={app().name}
                          disabled={blocked()}
                          press={() => optInTarget.set(app())}
                        />
                      </View>
                    </If>
                  </View>
                );
              }}
            </List>
          </View>
        )}
      </If>

      <View class="px-4 pb-3 flex-row justify-end">
        <HelpButton id="mixer-help" shortcuts={MIXER_SHORTCUTS} open={helpOpen()} onOpenChange={helpOpen.set} />
      </View>

      <If when={optInTarget()}>
        {app => (
          <DialogBox
            id="mixer-optin-dialog"
            open
            title={`Enable mixing for ${app().name}?`}
            description="Call apps like Discord and Teams are excluded by default so screen shares do not re-capture call audio through Bip. Enable mixing only if you want per-app volume control here."
            onClose={() => optInTarget.set(null)}
            actions={
              <>
                <Control id="mixer-optin-cancel" label="Cancel" press={() => optInTarget.set(null)} />
                <Control
                  id="mixer-optin-confirm"
                  label="Enable Mixing"
                  selected
                  press={() => void confirmOptIn(app())}
                />
              </>
            }
          />
        )}
      </If>
    </View>
  );
}
