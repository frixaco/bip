import { Scroll, Storage, Text, View, cleanup, resource, signal, type JSX, type Signal } from "nsh";
import { Button } from "nsh/base";
import { Window, currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { capabilities, message, profile, refresh, save } from "../state/profile";
import { Surface } from "../ui";
import { Chip, Control, Toggle } from "../ui/Controls";
import { Icon, type IconName } from "../ui/Icons";
import { cardSurface } from "../ui/tokens";
import {
  ChordRecorder,
  clearRecording,
  openKeyboardSettings,
  recordingShortcut,
} from "../settings/Bindings";

export const ONBOARDING_STORAGE_KEY = "bip.onboarding.v1";

export const onboardingOpen: Signal<boolean> = signal(false);

type ClipboardStatus = {
  enabled?: boolean;
  consented?: boolean;
  always_allowed?: boolean;
  running?: boolean;
  bytes?: number;
};

type AccessibilityStatus = {
  granted: boolean;
  settingsFront?: boolean;
};

function isActiveLoginStatus(status: string | undefined | null): boolean {
  return (
    status === "NotRegistered"
    || status === "Disabled"
    || status === "Enabled"
    || status === "RequiresApproval"
    || status === "NotFound"
  );
}

export async function initOnboarding(): Promise<void> {
  try {
    const done = await Storage.getItem(ONBOARDING_STORAGE_KEY);
    if (done === "done") return;
    const loginStatus = await Bip.login().catch(() => undefined);
    if (!isActiveLoginStatus(loginStatus)) return;
    onboardingOpen.set(true);
  } catch {
    // Keep startup resilient if storage or login status cannot be probed.
  }
}

export function reopenOnboarding(): void {
  onboardingOpen.set(true);
  queueMicrotask(() => {
    Window.get("onboarding")?.focus();
  });
}

function SetupCard(p: {
  id: string;
  icon: IconName;
  iconTone?: "secondary" | "primary";
  title: string;
  note: string;
  badge?: JSX.Element;
  trailing?: JSX.Element;
  children?: JSX.Element;
}) {
  return (
    <View testID={p.id} role="region" accessibilityLabel={p.title} class={`${cardSurface} px-4 py-3 gap-2.5`}>
      <View class="flex-row items-center gap-3">
        <View class="size-8 rounded-[8px] bg-secondary border border-divider items-center justify-center">
          <Icon name={p.icon} size={15} tone={p.iconTone ?? "secondary"} />
        </View>
        <View class="flex-1 gap-0.5">
          <View class="flex-row items-center gap-2">
            <Text class="text-[13px] font-medium text-foreground">{p.title}</Text>
            {p.badge}
          </View>
          <Text class="text-[11px] text-muted-foreground">{p.note}</Text>
        </View>
        {p.trailing}
      </View>
      <If when={p.children}>
        {body => <View class="flex-row flex-wrap items-center gap-2 pl-11">{body()}</View>}
      </If>
    </View>
  );
}

function OnboardingContent() {
  const win = currentWindow();
  const error = signal("");
  const savingToggle = signal(false);
  const axOverride = signal<boolean | null>(null);

  const login = resource(() => Bip.login().catch(() => "Unavailable"));
  const clip = resource(
    () =>
      Bip.clipboard("status", 0, "", "")
        .then(res => (res && typeof res === "object" ? (res as ClipboardStatus) : null))
        .catch(() => null),
  );

  let disposed = false;
  let pollTimer: ReturnType<typeof setTimeout> | undefined;
  let pollRevision = 0;
  let pollDeadline = Date.now() + 120_000;
  let permTimer: ReturnType<typeof setTimeout> | undefined;

  const fail = (err: unknown) => {
    const text = String(err);
    if (!disposed) error.set(text);
    message.set(text);
  };

  const toggleChord = () => {
    const hotkeys = profile()?.values?.hotkeys ?? {};
    const entry = Object.entries(hotkeys).find(([, cmd]) => cmd === "bip.toggle");
    return entry?.[0] ?? "";
  };

  const axGranted = () => {
    const probed = axOverride();
    if (probed !== null) return probed;
    return !profile()?.needsAccessibility;
  };

  const screenGranted = () => !!profile()?.screenAccess;
  const audioGranted = () => !!profile()?.audioAccess;
  const clipRunning = () => !!clip()?.running;
  const clipAlwaysAllowed = () => !!clip()?.always_allowed;

  const loginStatus = () => login();
  const loginUnavailable = () =>
    !loginStatus() || loginStatus() === "Unavailable";
  const loginChecked = () =>
    loginStatus() === "Enabled" || loginStatus() === "RequiresApproval";
  const loginNote = () => {
    if (loginStatus() === "RequiresApproval") {
      return `Allow Bip in ${capabilities().settingsAppName} → Login Items.`;
    }
    if (loginUnavailable()) {
      return "Install Bip to start at login.";
    }
    return "Launch Bip automatically at login and recover after crashes.";
  };

  async function pollAccessibility(scheduleNext: boolean) {
    const current = ++pollRevision;
    if (pollTimer) clearTimeout(pollTimer);
    try {
      const raw = await Bip.request({ method: "accessibility.status" }).catch(() => null);
      if (disposed || current !== pollRevision) return;
      if (raw && typeof raw === "object" && "granted" in raw) {
        const nextGranted = Boolean((raw as AccessibilityStatus).granted);
        const wasGranted = axOverride();
        axOverride.set(nextGranted);
        if (nextGranted && wasGranted === false) {
          void refresh("accessibility");
        }
        if (!nextGranted && scheduleNext && Date.now() < pollDeadline) {
          pollTimer = setTimeout(() => void pollAccessibility(true), 1000);
        }
      } else if (profile()?.needsAccessibility && scheduleNext && Date.now() < pollDeadline) {
        await refresh("accessibility");
        if (!disposed && current === pollRevision && profile()?.needsAccessibility && Date.now() < pollDeadline) {
          pollTimer = setTimeout(() => void pollAccessibility(true), 1000);
        }
      }
    } catch {
      if (!disposed && scheduleNext && Date.now() < pollDeadline) {
        pollTimer = setTimeout(() => void pollAccessibility(true), 1500);
      }
    }
  }

  function scheduleMediaPermissionPoll() {
    if (permTimer) clearTimeout(permTimer);
    if (disposed || (screenGranted() && audioGranted())) return;
    permTimer = setTimeout(async () => {
      if (disposed) return;
      try {
        await refresh("config");
      } catch {
        // Keep polling resilient.
      }
      scheduleMediaPermissionPoll();
    }, 1500);
  }

  cleanup(
    win.on("focusChange", ({ focused }) => {
      if (!focused || disposed) return;
      pollDeadline = Date.now() + 120_000;
      void pollAccessibility(true);
      void refresh("config");
      scheduleMediaPermissionPoll();
      clip.refetch();
      login.refetch();
    }),
  );

  cleanup(() => {
    disposed = true;
    if (pollTimer) clearTimeout(pollTimer);
    if (permTimer) clearTimeout(permTimer);
  });

  void pollAccessibility(true);
  scheduleMediaPermissionPoll();

  async function bindToggle(chord: string) {
    const normalized = chord.trim();
    if (savingToggle() || !normalized) return;
    savingToggle.set(true);
    error.set("");
    try {
      const prev = toggleChord();
      const ok = await save("hotkeys", normalized, "bip.toggle");
      if (!ok) {
        if (!disposed) error.set(message() || "Could not save shortcut.");
        return;
      }
      if (prev && prev !== normalized) {
        const cleared = await save("hotkeys", prev, null);
        if (!cleared && !disposed) {
          error.set(message() || "Could not remove previous shortcut.");
        }
      }
    } catch (e) {
      fail(e);
    } finally {
      if (!disposed) savingToggle.set(false);
    }
  }

  async function clearToggle() {
    const prev = toggleChord();
    if (savingToggle() || !prev) return;
    savingToggle.set(true);
    try {
      const ok = await save("hotkeys", prev, null);
      if (!ok && !disposed) {
        error.set(message() || "Could not clear shortcut.");
      }
    } catch (e) {
      fail(e);
    } finally {
      if (!disposed) savingToggle.set(false);
    }
  }

  async function openProvider(name: string) {
    error.set("");
    try {
      await Bip.provider(name);
      if (name === "accessibility") {
        pollDeadline = Date.now() + 120_000;
        void pollAccessibility(true);
      }
    } catch (e) {
      fail(e);
    }
  }

  async function toggleClipboard(enabled: boolean) {
    error.set("");
    try {
      await Bip.clipboard(enabled ? "enable" : "disable", 0, "", "");
      await refresh("config");
    } catch (e) {
      fail(e);
    }
    if (!disposed) clip.refetch();
  }

  async function requestPasteboard() {
    error.set("");
    try {
      await Bip.clipboard("request", 0, "", "");
    } catch (e) {
      fail(e);
    }
    if (!disposed) clip.refetch();
  }

  async function toggleLogin(enabled: boolean) {
    error.set("");
    try {
      await Bip.login(enabled);
    } catch (e) {
      fail(e);
    }
    if (!disposed) login.refetch();
  }

  async function completeOnboarding() {
    clearRecording();
    try {
      await Storage.setItem(ONBOARDING_STORAGE_KEY, "done");
    } catch {
      // Still close the window even if storage rejects.
    }
    onboardingOpen.set(false);
  }

  const caps = () => capabilities();
  const macStyle = () => caps().modifierStyle === "mac";
  const suggestedChord = () => (macStyle() ? "cmd+space" : "alt+space");
  const suggestedLabel = () => (macStyle() ? "Use ⌘Space" : "Use Alt+Space");

  return (
    <Surface opaque>
      <View class="flex-1 bg-background">
        <View
          testID="onboarding-header"
          class="px-6 pt-5 pb-4 border-b border-divider flex-row items-center gap-3.5"
          desktop={{ windowDrag: true }}
        >
          <View class="size-10 rounded-[11px] bg-secondary border border-border items-center justify-center">
            <Icon name="sparkles" size={18} tone="foreground" />
          </View>
          <View class="flex-1 gap-0.5">
            <Text testID="onboarding-title" class="text-[18px] font-semibold text-foreground">
              Welcome to Bip
            </Text>
            <Text class="text-[12px] text-secondary-foreground">
              Set your shortcut, preferences, and system access.
            </Text>
          </View>
        </View>

        <Scroll
          testID="onboarding-scroll"
          accessibilityLabel="Bip setup checklist"
          class="flex-1"
          contentClass="px-6 py-4 gap-3"
          keyboardShouldPersistTaps="always"
          desktop={{ windowDrag: false }}
        >
          <SetupCard
            id="onboarding-card-shortcut"
            icon="keyboard"
            iconTone={toggleChord() ? "primary" : "secondary"}
            title="Global Shortcut"
            note={
              toggleChord()
                ? "Press anywhere to open Bip."
                : macStyle()
                  ? "Assign a shortcut to open Bip. Disable Spotlight’s shortcut to use ⌘Space."
                  : "Assign a shortcut to open Bip anywhere."
            }
            badge={
              <If when={toggleChord()}>
                <Chip id="onboarding-shortcut-status" label="Set" icon="check" tone="primary" />
              </If>
            }
            trailing={
              <If when={toggleChord()}>
                <ChordRecorder
                  id="onboarding-shortcut-record"
                  value={toggleChord()}
                  idleLabel="Change…"
                  onRecord={chord => void bindToggle(chord)}
                  onClear={() => void clearToggle()}
                />
              </If>
            }
            children={!toggleChord() ? (
              <>
                <Button
                  testID="onboarding-shortcut-cmd-space"
                  accessibilityLabel={suggestedLabel()}
                  disabled={savingToggle()}
                  onPress={() => void bindToggle(suggestedChord())}
                  class="h-7 px-2.5 rounded-[7px] border border-primary-border bg-primary-soft hover:bg-accent focus-visible:bg-accent flex-row items-center disabled:opacity-50"
                >
                  <Text class="text-[12px] font-medium text-primary">{suggestedLabel()}</Text>
                </Button>
                <ChordRecorder
                  id="onboarding-shortcut-record"
                  value=""
                  idleLabel="Record Custom…"
                  onRecord={chord => void bindToggle(chord)}
                />
                <If when={macStyle()}>
                  <Button
                    testID="onboarding-shortcut-settings"
                    accessibilityLabel="Open Keyboard Shortcuts"
                    onPress={() => void openKeyboardSettings()}
                    class="h-7 px-2 rounded-[7px] hover:bg-secondary focus-visible:bg-accent flex-row items-center gap-1"
                  >
                    <Text class="text-[11px] text-muted-foreground">Spotlight settings</Text>
                    <Icon name="external-link" size={11} tone="muted" />
                  </Button>
                </If>
              </>
            ) : undefined}
          />

          <If when={caps().supportsAccessibilityPrompt}>
            <SetupCard
              id="onboarding-card-accessibility"
              icon={axGranted() ? "unlock" : "lock"}
              iconTone={axGranted() ? "primary" : "secondary"}
              title="Accessibility (Full Control)"
              note={
                axGranted()
                  ? "Bip has full control for clipboard paste, cleaning mode, media HUD, and ⌘Tab."
                  : "Needed for clipboard paste, cleaning mode, media HUD, and App Switcher. Choose Override System Protections."
              }
              badge={
                <If
                  when={axGranted()}
                  else={<Chip id="onboarding-ax-status" label="Required" tone="muted" />}
                >
                  <Chip id="onboarding-ax-status" label="Allowed" icon="check" tone="primary" />
                </If>
              }
            >
              <If when={!axGranted()}>
                <Control
                  id="onboarding-grant-ax"
                  label="Grant Access"
                  subject="Accessibility"
                  press={() => void openProvider("accessibility")}
                />
                <Control
                  id="onboarding-reveal-bip"
                  label={`Show Bip in ${caps().fileManagerName}`}
                  press={() => void openProvider("reveal-bip")}
                />
              </If>
            </SetupCard>
          </If>

          <If when={caps().supportsScreenRecordingPrompt}>
            <SetupCard
              id="onboarding-card-screen"
              icon="eye"
              iconTone={screenGranted() ? "primary" : "secondary"}
              title="Screen Recording"
              note="Optional — enables live window previews in the App Switcher."
              badge={
                <If
                  when={screenGranted()}
                  else={<Chip id="onboarding-screen-status" label="Optional" tone="muted" />}
                >
                  <Chip id="onboarding-screen-status" label="Allowed" icon="check" tone="primary" />
                </If>
              }
              trailing={
                <If when={!screenGranted()}>
                  <Control
                    id="onboarding-grant-screen"
                    label="Grant Access"
                    subject="Screen Recording"
                    press={() => void openProvider("screen-recording")}
                  />
                </If>
              }
            />
          </If>

          <If when={caps().supportsAudioRecordingPrompt}>
            <SetupCard
              id="onboarding-card-audio"
              icon="volume"
              iconTone={audioGranted() ? "primary" : "secondary"}
              title="System Audio Recording"
              note={audioGranted()
                ? "Enabled — Volume Mixer can adjust per-app audio levels and boost."
                : "Optional — scroll down to “System Audio Recording Only” in that pane and enable Bip."}
              badge={
                <If
                  when={audioGranted()}
                  else={<Chip id="onboarding-audio-status" label="Optional" tone="muted" />}
                >
                  <Chip id="onboarding-audio-status" label="Allowed" icon="check" tone="primary" />
                </If>
              }
              trailing={
                <If when={!audioGranted()}>
                  <Control
                    id="onboarding-grant-audio"
                    label="Open Settings"
                    press={() => {
                      void openProvider("audio");
                      scheduleMediaPermissionPoll();
                    }}
                  />
                </If>
              }
            />
          </If>

          <SetupCard
            id="onboarding-card-clipboard"
            icon="clipboard"
            iconTone={clipRunning() ? "primary" : "secondary"}
            title="Clipboard History"
            note={
              !caps().supportsPasteboardPermission
                ? "Opt-in local clipboard history for text, links, colors, images, and files."
                : clipAlwaysAllowed()
                  ? "Opt-in local history is active with Always Allow pasteboard access."
                  : "Opt-in local history. Request Pasteboard Access to allow Always Allow in macOS."
            }
            badge={
              <If when={caps().supportsPasteboardPermission}>
                <If
                  when={clipAlwaysAllowed()}
                  else={<Chip id="onboarding-clipboard-status" label="Opt-in" tone="muted" />}
                >
                  <Chip id="onboarding-clipboard-status" label="Always Allow" icon="check" tone="primary" />
                </If>
              </If>
            }
            trailing={
              <Toggle
                id="onboarding-clipboard"
                label="Clipboard History"
                checked={clipRunning()}
                set={v => void toggleClipboard(v)}
              />
            }
            children={caps().supportsPasteboardPermission && !clipAlwaysAllowed() ? (
              <Control
                id="onboarding-clipboard-request"
                label="Request Pasteboard Access"
                press={() => void requestPasteboard()}
              />
            ) : undefined}
          />

          <SetupCard
            id="onboarding-card-login"
            icon="power"
            iconTone={loginChecked() ? "primary" : "secondary"}
            title="Start at Login"
            note={loginNote()}
            trailing={
              <Toggle
                id="onboarding-login"
                label="Start at Login"
                checked={loginChecked()}
                disabled={loginUnavailable()}
                set={v => void toggleLogin(v)}
      smoothWheel
              />
            }
          />
        </Scroll>

        <View
          testID="onboarding-footer"
          class="px-6 py-3.5 border-t border-divider flex-row items-center justify-between gap-3"
        >
          <View class="flex-1">
            <If when={error()}>
              <Text testID="onboarding-error" class="text-[11px] text-destructive line-clamp-2">
                {error()}
              </Text>
            </If>
          </View>
          <View class="flex-row items-center gap-2">
            <Control
              id="onboarding-skip"
              label="Skip for now"
              press={() => void completeOnboarding()}
            />
            <Button
              testID="onboarding-finish"
              accessibilityLabel="Finish"
              onPress={() => void completeOnboarding()}
              class="h-7 px-3.5 rounded-[8px] bg-primary border border-primary items-center justify-center focus-visible:border-ring"
            >
              <Text class="text-[12px] font-medium text-primary-foreground">Finish</Text>
            </Button>
          </View>
        </View>
      </View>
    </Surface>
  );
}

export function OnboardingWindow(): JSX.Element {
  return (
    <Window
      id="onboarding"
      title="Welcome to Bip"
      kind="normal"
      open={onboardingOpen()}
      onOpenChange={e => {
        if (!e.open) {
          clearRecording();
          onboardingOpen.set(false);
        }
      }}
      defaultSize={{ width: 620, height: 580 }}
      defaultPosition="center"
      closeOnEscape={!recordingShortcut()}
      resizable={false}
      maximizable={false}
      frame="none"
      transparent
    >
      <If when={onboardingOpen()}>
        <OnboardingContent />
      </If>
    </Window>
  );
}
