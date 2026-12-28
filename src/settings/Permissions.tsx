import { Text, View, cleanup, resource, signal } from "nsh";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { reopenOnboarding } from "../onboarding/Onboarding";
import { capabilities, message, profile, refresh } from "../state/profile";
import { Chip, Control, Option, Toggle } from "../ui/Controls";
import { Icon } from "../ui/Icons";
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
      <View class="flex-row items-center justify-between gap-3 px-1">
        <Text class="flex-1 text-[12px] text-secondary-foreground">
          Inspect live macOS permission grants and re-authorize any revoked access.
        </Text>
        <Control
          id="permissions-refresh"
          label={refreshing() ? "Refreshing…" : "Refresh Status"}
          disabled={refreshing()}
          press={() => void refreshAll()}
        />
      </View>

      <View testID="permissions-accessibility" class={`${cardSurface} px-4 py-3 gap-2.5`}>
        <View class="flex-row items-center gap-3">
          <View class="size-8 rounded-[8px] bg-secondary border border-divider items-center justify-center">
            <Icon name={axGranted() ? "unlock" : "lock"} size={15} tone={axGranted() ? "primary" : "secondary"} />
          </View>
          <View class="flex-1 gap-0.5">
            <View class="flex-row items-center gap-2">
              <Text class="text-[13px] font-medium text-foreground">Accessibility (Full Control)</Text>
              <If
                when={axGranted()}
                else={<Chip id="permissions-ax-status" label="Required" tone="muted" />}
              >
                <Chip id="permissions-ax-status" label="Allowed" icon="check" tone="primary" />
              </If>
            </View>
            <Text class="text-[11px] text-muted-foreground">
              {axGranted()
                ? "Bip can control the entire Mac for paste, cleaning mode, media HUD, and ⌘Tab."
                : `In ${capabilities().settingsAppName}, add Bip and choose Override System Protections for full control.`}
            </Text>
          </View>
          <Control
            id="permissions-ax-open"
            label="Open Settings"
            subject="Accessibility"
            press={() => void requestAccessibility()}
          />
        </View>
        <View class="flex-row justify-end">
          <Control
            id="permissions-reveal-bip"
            label={`Show Bip in ${capabilities().fileManagerName}`}
            press={() => void Bip.provider("reveal-bip").catch(fail)}
          />
        </View>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Screen Recording"
          note={
            profile()?.screenAccess
              ? "Live window previews are enabled in the App Switcher."
              : "Optional — needed for window previews in the ⌘Tab App Switcher."
          }
        >
          <If
            when={profile()?.screenAccess}
            else={<Chip id="permissions-screen-status" label="Not granted" tone="muted" />}
          >
            <Chip id="permissions-screen-status" label="Allowed" icon="check" tone="primary" />
          </If>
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
            ? "Enabled — Volume Mixer can adjust per-app audio levels and boost."
            : "Optional — scroll down to “System Audio Recording Only” in that pane and enable Bip."}
          last
        >
          <If
            when={profile()?.audioAccess}
            else={<Chip id="permissions-audio-status" label="Not granted" tone="muted" />}
          >
            <Chip id="permissions-audio-status" label="Allowed" icon="check" tone="primary" />
          </If>
          <Control
            id="permissions-audio-open"
            label="Open Settings"
            subject="System Audio"
            press={() => void Bip.provider("audio").catch(fail)}
          />
        </Option>
      </View>

      <View class="gap-1.5">
        <Text class="px-1 text-[11px] font-medium text-muted-foreground">Clipboard & Pasteboard</Text>
        <View class={`${cardSurface} px-4 py-1`}>
          <Option
            title="Clipboard capture"
            note={
              clip()?.always_allowed
                ? "Pasteboard access is set to Always Allow."
                : "Request pasteboard access so macOS prompts for Always Allow."
            }
          >
            <If
              when={clip()?.always_allowed}
              else={<Chip id="permissions-clipboard-status" label="Not granted" tone="muted" />}
            >
              <Chip id="permissions-clipboard-status" label="Always Allow" icon="check" tone="primary" />
            </If>
            <Toggle
              id="permissions-clipboard-toggle"
              label="Capture clipboard history"
              checked={!!clip()?.running}
              set={v => void toggleClipboard(v)}
            />
          </Option>
          <View class="flex-row items-center justify-end gap-2 py-2.5">
            <Control
              id="permissions-clipboard-refresh"
              label="Refresh"
              press={() => clip.refetch()}
            />
            <Control
              id="permissions-clipboard-request"
              label="Request Pasteboard Access"
              press={() => void requestPasteboard()}
            />
          </View>
        </View>
      </View>

      <View class="gap-1.5">
        <Text class="px-1 text-[11px] font-medium text-muted-foreground">Setup Wizard</Text>
        <View class={`${cardSurface} px-4 py-1`}>
          <Option
            title="First-run onboarding"
            note="Walk through global shortcut, permissions, clipboard, and login setup again."
            last
          >
            <Control
              id="permissions-reopen-onboarding"
              label="Re-open Onboarding…"
              press={() => reopenOnboarding()}
            />
          </Option>
        </View>
      </View>
    </View>
  );
}
