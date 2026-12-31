import { Text, View, cleanup, resource, signal } from "nsh";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { reopenOnboarding } from "../onboarding/Onboarding";
import { capabilities, message, profile, refresh } from "../state/profile";
import { Control, Option, Toggle } from "../ui/Controls";
import { cardSurface } from "../ui/tokens";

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

export function Permissions() {
  const win = currentWindow();
  const axOverride = signal<boolean | null>(null);
  const refreshing = signal(false);

  const clip = resource(
    () =>
      Bip.clipboard("status", 0, "", "")
        .then(res => (res && typeof res === "object" ? (res as ClipboardStatus) : null))
        .catch(() => null),
  );

  let disposed = false;
  let deadline = 0;
  let revision = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const fail = (error: unknown) => message.set(String(error));

  const axGranted = () => {
    const probed = axOverride();
    if (probed !== null) return probed;
    return !profile()?.needsAccessibility;
  };

  async function checkAccessibility() {
    const current = ++revision;
    if (timer) clearTimeout(timer);
    try {
      const raw = await Bip.request({ method: "accessibility.status" }).catch(() => null);
      if (disposed || current !== revision) return;
      if (raw && typeof raw === "object" && "granted" in raw) {
        const access = raw as AccessibilityStatus;
        axOverride.set(Boolean(access.granted));
        if (access.granted) {
          const restore = Date.now() < deadline && access.settingsFront && win.state()?.visible;
          deadline = 0;
          if (restore) win.focus();
          await refresh("accessibility");
        } else if (Date.now() < deadline) {
          timer = setTimeout(() => void checkAccessibility(), 750);
        }
      }
    } catch (e) {
      fail(e);
    }
  }

  async function requestAccessibility() {
    try {
      await Bip.provider("accessibility");
      if (disposed) return;
      deadline = Date.now() + 120_000;
      await checkAccessibility();
    } catch (e) {
      fail(e);
    }
  }

  async function refreshAll() {
    if (refreshing()) return;
    refreshing.set(true);
    try {
      await refresh("config");
      await Bip.login().catch(() => undefined);
      await checkAccessibility();
      clip.refetch();
    } catch (e) {
      fail(e);
    } finally {
      if (!disposed) refreshing.set(false);
    }
  }

  async function toggleClipboard(enabled: boolean) {
    try {
      await Bip.clipboard(enabled ? "enable" : "disable", 0, "", "");
      await refresh("config");
    } catch (e) {
      fail(e);
    }
    if (!disposed) clip.refetch();
  }

  async function requestPasteboard() {
    try {
      await Bip.clipboard("request", 0, "", "");
    } catch (e) {
      fail(e);
    }
    if (!disposed) clip.refetch();
  }

  cleanup(
    win.on("focusChange", ({ focused }) => {
      if (!focused || disposed) return;
      void checkAccessibility();
      void refresh("config");
      clip.refetch();
    }),
  );

  cleanup(() => {
    disposed = true;
    if (timer) clearTimeout(timer);
  });

  void checkAccessibility();

  return (
    <View testID="permissions-pane" class="gap-3.5">
      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Accessibility (Full Control)"
          note={axGranted()
            ? "Enables paste, Cleaning Mode, media keys and ⌘Tab."
            : `In ${capabilities().settingsAppName}, add Bip and choose Override System Protections.`}
        >
          <Text class="text-[12px] text-secondary-foreground">{axGranted() ? "Allowed" : "Not granted"}</Text>
          <Control
            id="permissions-ax-open"
            label="Open Settings"
            subject="Accessibility"
            press={() => void requestAccessibility()}
          />
        </Option>
        <Option title="Screen Recording" note="Show window previews in the App Switcher.">
          <Text class="text-[12px] text-secondary-foreground">{profile()?.screenAccess ? "Allowed" : "Not granted"}</Text>
          <Control
            id="permissions-screen-open"
            label="Open Settings"
            subject="Screen Recording"
            press={() => void Bip.provider("screen-recording").catch(fail)}
          />
        </Option>

        <Option
          title="System Audio Recording"
          note={profile()?.audioAccess
            ? "Adjust each app’s volume in the Volume Mixer."
            : "For per-app volume, enable Bip under “System Audio Recording Only”."}
          last
        >
          <Text class="text-[12px] text-secondary-foreground">{profile()?.audioAccess ? "Allowed" : "Not granted"}</Text>
          <Control
            id="permissions-audio-open"
            label="Open Settings"
            subject="System Audio"
            press={() => void Bip.provider("audio").catch(fail)}
          />
        </Option>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Capture clipboard history"
          note={clip()?.always_allowed
            ? "Pasteboard access is set to Always Allow."
            : "Choose Always Allow to save copies locally."}
          last
        >
          <If when={!clip()?.always_allowed}>
            <Control
              id="permissions-clipboard-request"
              label="Request Pasteboard Access"
              press={() => void requestPasteboard()}
            />
          </If>
          <Toggle
            id="permissions-clipboard-toggle"
            label="Capture clipboard history"
            checked={!!clip()?.running}
            set={v => void toggleClipboard(v)}
          />
        </Option>
      </View>

      <View class="flex-row items-center gap-2">
        <Control
          id="permissions-reopen-onboarding"
          label="Reopen Setup…"
          press={reopenOnboarding}
        />
        <View class="flex-1" />
        <Control
          id="permissions-reveal-bip"
          label={`Show Bip in ${capabilities().fileManagerName}`}
          press={() => void Bip.provider("reveal-bip").catch(fail)}
        />
        <Control
          id="permissions-refresh"
          label={refreshing() ? "Refreshing…" : "Refresh Status"}
          disabled={refreshing()}
          press={() => void refreshAll()}
        />
      </View>
    </View>
  );
}
