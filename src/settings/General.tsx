import { Text, View, computed, keymap, resource, signal } from "nsh";
import { Button } from "nsh/base";
import { Bip } from "bip-native";
import { capabilities, configPathFor, message, profile, refresh, save, section } from "../state/profile";
import {
  checkForUpdates,
  installReadyUpdate,
  readyUpdate,
  runningVersionLabel,
  updateStatus,
} from "../state/updates";
import { Choices, Control, Field, Option, Toggle } from "../ui/Controls";
import { cardSurface } from "../ui/tokens";
import { ToggleOnboarding } from "./Bindings";

type ExtendedValues = NonNullable<ReturnType<typeof profile>>["values"] & {
  mixer?: { allow_excluded?: string[] };
};

const values = () => profile()?.values as ExtendedValues | undefined;

const overridePath = (key: string) => {
  const src = profile()?.sources?.[key];
  return src && src !== "config.toml" ? configPathFor(src) : undefined;
};

const DISCORD_BUNDLES = ["com.hnc.Discord", "com.hnc.DiscordPTB", "com.hnc.DiscordCanary"] as const;
const TEAMS_BUNDLES = ["com.microsoft.teams2", "com.microsoft.teams"] as const;

export function General() {
  const currency = signal(values()?.calculator?.currency || profile()?.currency || "");
  const apply = () => save("calculator", "currency", currency().trim().toUpperCase() || null);
  const login = resource(() => Bip.login().catch(() => "Unavailable"));
  const toggleLogin = async (value: boolean) => {
    try { await Bip.login(value); }
    catch (e) { message.set(String(e)); }
    login.refetch();
  };
  const loginStatus = () => login();
  const loginUnavailable = () =>
    !loginStatus() || loginStatus() === "Unavailable";
  const loginChecked = () =>
    loginStatus() === "Enabled" || loginStatus() === "RequiresApproval";
  const loginNote = () => {
    if (loginStatus() === "RequiresApproval") {
      return "Allow Bip in System Settings → Login Items.";
    }
    if (loginUnavailable()) {
      return capabilities().supportsPackageContents
        ? "Install Bip.app in ~/Applications to start at login."
        : "Start at login is unavailable in isolated development profiles.";
    }
    return "Restart after a crash. Turning this off may quit Bip.";
  };
  const checkingUpdates = () => {
    const phase = updateStatus().phase;
    return phase === "checking" || phase === "downloading";
  };
  const updateNote = () => {
    const status = updateStatus();
    if (!status.message) return runningVersionLabel();
    if (status.phase === "downloading" && status.progress != null) {
      return `${status.message} (${Math.round(status.progress * 100)}%)`;
    }
    return status.message;
  };
  const toggleKey = () => {
    const hotkeys = values()?.hotkeys ?? {};
    const entry = Object.entries(hotkeys).find(([, cmd]) => cmd === "bip.toggle");
    return entry
      ? keymap.label(
          entry[0]
            .replace(/\b(cmd|command|meta|super)\b/gi, "mod")
            .replace(/\b(opt|option)\b/gi, "alt")
            .replace(/\bcontrol\b/gi, "ctrl")
            .replace(/\breturn\b/gi, "enter"),
        )
      : "Not set";
  };

  const allowExcluded = () => values()?.mixer?.allow_excluded ?? [];
  const discordAllowed = () => DISCORD_BUNDLES.some(bundle => allowExcluded().includes(bundle));
  const teamsAllowed = () => TEAMS_BUNDLES.some(bundle => allowExcluded().includes(bundle));
  const setAppOptIn = (bundles: readonly string[], enabled: boolean) => {
    const remaining = allowExcluded().filter(bundle => !bundles.includes(bundle));
    const next = enabled ? [...remaining, ...bundles] : remaining;
    return save("mixer", "allow_excluded", next);
  };

  const hiddenIds = () => Object.keys(values()?.hidden ?? {}).filter(k => values()?.hidden?.[k]);

  return (
    <View class="gap-3.5">
      <ToggleOnboarding />

      <View class={`${cardSurface} px-4 py-1`}>
        <Option title="Open Bip" note="Global shortcut to toggle Bip" configPath={overridePath("hotkeys")}>
          <Control id="go-hotkeys" label={toggleKey()} press={() => section.set("hotkeys")} />
        </Option>
        <Option title="Start at login" note={loginNote()}>
          <Toggle
            id="login"
            label="Start at login"
            checked={loginChecked()}
            disabled={loginUnavailable()}
            set={toggleLogin}
          />
        </Option>
        <Option title="Resume last search" configPath={overridePath("launcher.reopen_within")}>
          <Choices
            id="resume"
            options={{ "0s": "Never", "30s": "30 sec", "1m": "1 min" }}
            value={values()?.launcher?.reopen_within ?? "30s"}
            set={v => save("launcher", "reopen_within", v)}
          />
        </Option>
        <Option title="Web search" configPath={overridePath("web_search.with")}>
          <Choices
            id="web"
            options={{ google: "Google", claude: "Claude", chatgpt: "ChatGPT" }}
            value={values()?.web_search?.with ?? "google"}
            set={v => save("web_search", "with", v)}
          />
        </Option>
        <Option title="Currency" note="Default target for currency conversions." configPath={overridePath("calculator.currency")}>
          <View class="w-[78px] flex-row">
            <Field id="currency" label="ISO code" value={currency()} set={currency.set} submit={apply} />
          </View>
          <Control id="apply-currency" label="Set" press={apply} />
        </Option>
        <Option title="Automatic updates" note="How Bip handles new releases." configPath={overridePath("updates.mode")}>
          <Choices
            id="updates-mode"
            options={{ install: "Install", ask: "Ask", off: "Off" }}
            value={values()?.updates?.mode ?? "ask"}
            set={v => save("updates", "mode", v)}
          />
        </Option>
        <Option
          title="Software updates"
          note={updateNote()}
          last
        >
          <View class="flex-row items-center gap-2">
            <If when={updateStatus().message}>
              <Text testID="updates-version" class="text-[11px] tabular-nums text-muted-foreground">
                {runningVersionLabel()}
              </Text>
            </If>
            <If when={readyUpdate()}>
              <Button
                testID="settings-restart-update"
                accessibilityLabel="Restart to Update"
                onPress={() => void installReadyUpdate({ force: true })}
                class="h-7 px-2.5 rounded-[8px] bg-primary border border-primary items-center justify-center focus-visible:border-ring"
              >
                <Text class="text-[12px] font-medium text-primary-foreground">Restart to Update</Text>
              </Button>
            </If>
            <Control
              id="check-updates"
              label={checkingUpdates() ? "Checking…" : "Check for Updates…"}
              disabled={checkingUpdates()}
              press={() => void checkForUpdates()}
            />
          </View>
        </Option>
      </View>

      <View class="gap-1.5">
        <Text class="px-1 text-[11px] font-medium text-muted-foreground">Audio & Volume Mixer</Text>
        <View class={`${cardSurface} px-4 py-1`}>
          <Option
            title="Pause on headphone disconnect"
            note={capabilities().supportsIsland
              ? "Mute speakers until playback stops. Quit Vorssaint first."
              : "Mute speakers until playback stops."}
            configPath={overridePath("audio.pause_on_disconnect")}
          >
            <Toggle
              id="headphones"
              label="Pause on headphone disconnect"
              checked={!!profile()?.headphones?.enabled}
              set={v => save("audio", "pause_on_disconnect", v)}
            />
          </Option>
          <If when={profile()?.headphones?.pending}>
            <Option title="Restore speakers" note="Playback may still be active.">
              <Control
                id="restore-speakers"
                label="Unmute"
                press={() => Bip.audio("restore-speakers", "", 0).catch(e => message.set(String(e)))}
              />
            </Option>
          </If>
          <Option
            title="Allow Discord in Volume Mixer"
            note="Excluded by default so call audio stays out of screen shares. Opting in lets Bip adjust Discord’s volume, which may include call audio in screen recordings."
            configPath={overridePath("mixer.allow_excluded")}
          >
            <Toggle
              id="mixer-allow-discord"
              label="Allow Discord in Volume Mixer"
              checked={discordAllowed()}
              set={v => setAppOptIn(DISCORD_BUNDLES, v)}
            />
          </Option>
          <Option
            title="Allow Microsoft Teams in Volume Mixer"
            note="Excluded by default so call audio stays out of screen shares. Opting in lets Bip adjust Teams’s volume, which may include call audio in screen recordings."
            configPath={overridePath("mixer.allow_excluded")}
            last
          >
            <Toggle
              id="mixer-allow-teams"
              label="Allow Microsoft Teams in Volume Mixer"
              checked={teamsAllowed()}
              set={v => setAppOptIn(TEAMS_BUNDLES, v)}
            />
          </Option>
        </View>
      </View>

      <If when={hiddenIds().length > 0}>
        <View class="gap-1.5">
          <Text class="px-1 text-[11px] font-medium text-muted-foreground">Hidden Results</Text>
          <View class={`${cardSurface} px-4 py-1`}>
            <Each of={hiddenIds()}>
              {(id, idx) => (
                <Option title={Bip.find(id())?.label || id()} note="Hidden from search" last={idx() === hiddenIds().length - 1}>
                  <Control id={`restore-${id()}`} label="Restore" press={() => save("hidden", id(), null)} />
                </Option>
              )}
            </Each>
          </View>
        </View>
      </If>
    </View>
  );
}

// Compare equivalent separators and dot components without rewriting the user's paths.
const folderKey = (path: string) => path.replace(/\/+/g, "/").replace(/\/\.(?=\/|$)/g, "").replace(/\/$/, "");

export function Files() {
  const path = signal("");
  const saving = signal(false);
  const roots = () => values()?.files?.roots ?? [];
  const folders = computed(() => new Set(roots().map(folderKey)));
  const duplicate = () => folders().has(folderKey(path().trim()));
  async function update(next: string[]) {
    if (saving()) return;
    saving.set(true);
    await save("files", "roots", next);
    saving.set(false);
  }
  async function add(root: string) {
    if (!root || saving() || folders().has(folderKey(root))) return;
    await update([...roots(), root]);
    if (path().trim() === root && roots().includes(root)) path.set("");
  }
  return (
    <View class="gap-3.5">
      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Search folders"
          note={roots().length ? "Indexed locally for instant fuzzy file search." : "Choose where Bip should look for files."}
          configPath={overridePath("files.roots")}
        >
          <If when={!folders().has("~")}>
            <Control id="home-root" label="Add Home" disabled={saving()} press={() => add("~")} />
          </If>
        </Option>
        <Each of={[...new Set(roots())]}>
          {root => (
            <Option path title={folderKey(root()) === "~" ? "Home" : root()}>
              <Control
                id={`remove-${root()}`}
                label="Remove"
                subject={root()}
                disabled={saving()}
                press={() => update(roots().filter(v => v !== root()))}
              />
            </Option>
          )}
        </Each>
        <View class="flex-row items-center gap-2 py-3">
          <Field
            label="Folder path, e.g. ~/Projects"
            id="root"
            value={path()}
            set={path.set}
            invalid={duplicate()}
            submit={() => add(path().trim())}
          />
          <Control
            id="add-root"
            label="Add"
            disabled={saving() || !path().trim() || duplicate()}
            press={() => add(path().trim())}
          />
        </View>
        <If when={duplicate()}>
          <Text class="pb-2 text-[12px] text-muted-foreground">Already in search folders.</Text>
        </If>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Option title="Return key" note="⌘Return does the other action." configPath={overridePath("files.enter")}>
          <Choices
            id="enter"
            options={{ reveal: "Show in Finder", open: "Open" }}
            value={values()?.files?.enter ?? "reveal"}
            set={v => save("files", "enter", v)}
          />
        </Option>
        <Option title="Include hidden files" configPath={overridePath("files.hidden")} last>
          <Toggle
            id="hidden"
            label="Include hidden files"
            checked={!!values()?.files?.hidden}
            set={v => save("files", "hidden", v)}
          />
        </Option>
      </View>
    </View>
  );
}

export function ClipboardSettings() {
  const status = resource(async () => await Bip.clipboard("status", 0, "", "") as { running: boolean; bytes: number; always_allowed: boolean });
  const toggle = async () => {
    try {
      await Bip.clipboard(status()?.running ? "disable" : "enable", 0, "", "");
      await refresh("config");
    } catch (e) { message.set(String(e)); }
    status.refetch();
  };
  return (
    <View class="gap-3.5">
      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Capture clipboard history"
          note={status()?.running ? "Stored locally. Concealed copies are skipped." : "Start capture only after allowing clipboard access."}
          configPath={overridePath("clipboard.enabled")}
        >
          <Toggle label="Capture clipboard history" id="capture" checked={!!status()?.running} set={toggle} />
        </Option>
        <Option title="Storage" note="History is unencrypted on this Mac." last>
          <Text class="text-[13px] tabular-nums text-foreground">{Math.ceil((status()?.bytes ?? 0) / 1024)} KB</Text>
        </Option>
      </View>

      <View class={`${cardSurface} px-4 py-2 gap-2.5`}>
        <Option
          title="Keep unpinned items"
          note="Shortening this period deletes older items immediately."
          configPath={overridePath("clipboard.keep")}
          last
        />
        <View class="gap-1.5 pb-1">
          <Each of={[["1d", "3d", "1w", "2w"], ["1mo", "3mo", "1y", "forever"]]}>
            {times => (
              <Choices
                id="retention"
                options={Object.fromEntries(times().map(t => [t, t]))}
                value={values()?.clipboard?.keep ?? "forever"}
                set={v => save("clipboard", "keep", v)}
              />
            )}
          </Each>
        </View>
      </View>
    </View>
  );
}
