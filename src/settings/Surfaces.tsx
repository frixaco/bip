import { Text, View } from "nsh";
import { Bip } from "bip-native";
import { guests, message, profile, refresh, save } from "../state/profile";
import { Choices, Control, Option, Toggle } from "../ui/Controls";
import { cardSurface } from "../ui/tokens";
import { Accessibility } from "./Accessibility";
import { WidgetPlacement } from "./Widgets";

type ExtendedIslandValues = NonNullable<NonNullable<ReturnType<typeof profile>>["values"]["island"]> & {
  modules?: string[];
  show_awake?: boolean;
  show_ai_limits?: boolean;
  show_servers?: boolean;
  show_shelf?: boolean;
  show_media_hud?: boolean;
};

const values = () => profile()?.values;
const islandValues = () => values()?.island as ExtendedIslandValues | undefined;
const open = (id: string) => Bip.provider(id).catch(e => message.set(String(e)));

const overridePath = (key: string) => {
  const src = profile()?.sources?.[key];
  return src && src !== "config.toml" ? `~/.config/bip/${src}` : undefined;
};

const DEFAULT_MODULES = ["ai_limits", "servers", "shelf"] as const;
const MODULE_LABELS: Record<string, { title: string; note: string }> = {
  ai_limits: { title: "AI Limits", note: "Remaining quota rings for Codex and Antigravity." },
  servers: { title: "Dev Servers", note: "Scrollable list of active local servers and processes." },
  shelf: { title: "File Shelf", note: "Full-width drag-and-drop file tray." },
};

export function IslandSettings() {
  const moduleOrder = () => {
    const configured = islandValues()?.modules ?? [];
    const valid = new Set<string>(DEFAULT_MODULES);
    const seen = new Set<string>();
    const ordered: string[] = [];
    for (const mod of configured) {
      if (valid.has(mod) && !seen.has(mod)) {
        seen.add(mod);
        ordered.push(mod);
      }
    }
    for (const mod of DEFAULT_MODULES) {
      if (!seen.has(mod)) ordered.push(mod);
    }
    return ordered;
  };

  function moveModule(index: number, delta: number) {
    const order = [...moduleOrder()];
    const nextIndex = index + delta;
    if (index < 0 || index >= order.length || nextIndex < 0 || nextIndex >= order.length) return;
    [order[index], order[nextIndex]] = [order[nextIndex], order[index]];
    void save("island", "modules", order);
  }

  return (
    <View class="gap-3.5">
      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Show Dynamic Island"
          note="Keep this off while another notch utility is running."
          configPath={overridePath("island.enabled")}
        >
          <Toggle
            id="enable-island"
            label="Show Dynamic Island"
            checked={!!islandValues()?.enabled}
            set={v => save("island", "enabled", v)}
          />
        </Option>
        <Option title="Open on" configPath={overridePath("island.open_on")}>
          <Choices
            id="island-open"
            options={{ hover: "Hover", click: "Click" }}
            value={islandValues()?.open_on ?? "hover"}
            set={v => save("island", "open_on", v)}
          />
        </Option>
        <Option title="Trackpad feedback" configPath={overridePath("island.haptics")}>
          <Toggle
            id="haptics"
            label="Trackpad feedback"
            checked={islandValues()?.haptics !== false}
            set={v => save("island", "haptics", v)}
          />
        </Option>
        <Option title="Full-screen apps" configPath={overridePath("island.full_screen")}>
          <Choices
            id="fullscreen"
            options={{ hide: "Hide", show: "Show" }}
            value={islandValues()?.full_screen ?? "hide"}
            set={v => save("island", "full_screen", v)}
          />
        </Option>
      </View>

      <View class="gap-1.5">
        <Text class="px-1 text-[11px] font-medium text-muted-foreground">Modules</Text>
        <View class={`${cardSurface} px-4 py-1`}>
          <Option
            title="Keep Awake pill"
            note="Show active Keep Awake timer in the closed notch."
            configPath={overridePath("island.show_awake")}
          >
            <Toggle
              id="island-show-awake"
              label="Keep Awake pill"
              checked={islandValues()?.show_awake !== false}
              set={v => save("island", "show_awake", v)}
            />
          </Option>
          <Option
            title="AI limits tile"
            note="Show remaining Codex and Antigravity quota in the expanded island."
            configPath={overridePath("island.show_ai_limits")}
          >
            <Toggle
              id="island-show-ai-limits"
              label="AI limits tile"
              checked={islandValues()?.show_ai_limits !== false}
              set={v => save("island", "show_ai_limits", v)}
            />
          </Option>
          <Option
            title="Dev servers tile"
            note="Show running local dev servers and processes."
            configPath={overridePath("island.show_servers")}
          >
            <Toggle
              id="island-show-servers"
              label="Dev servers tile"
              checked={islandValues()?.show_servers !== false}
              set={v => save("island", "show_servers", v)}
            />
          </Option>
          <Option
            title="File shelf"
            note="Show the drag-and-drop file tray at the bottom of the island."
            configPath={overridePath("island.show_shelf")}
          >
            <Toggle
              id="island-show-shelf"
              label="File shelf"
              checked={islandValues()?.show_shelf !== false}
              set={v => save("island", "show_shelf", v)}
            />
          </Option>
          <Option
            title="Volume & brightness HUD"
            note="Show transient level feedback in the island."
            configPath={overridePath("island.show_media_hud")}
          >
            <Toggle
              id="island-show-media-hud"
              label="Volume & brightness HUD"
              checked={islandValues()?.show_media_hud !== false}
              set={v => save("island", "show_media_hud", v)}
            />
          </Option>
        </View>
      </View>

      <View class="gap-1.5">
        <Text class="px-1 text-[11px] font-medium text-muted-foreground">Module Order</Text>
        <View class={`${cardSurface} px-4 py-1`}>
          <Each of={moduleOrder()} key={mod => mod}>
            {(mod, index) => (
              <Option
                title={MODULE_LABELS[mod()]?.title ?? mod()}
                note={MODULE_LABELS[mod()]?.note}
                configPath={index() === 0 ? overridePath("island.modules") : undefined}
              >
                <Control
                  id={`island-module-up-${mod()}`}
                  label="↑"
                  subject={`Move ${MODULE_LABELS[mod()]?.title ?? mod()} up`}
                  disabled={index() === 0}
                  press={() => moveModule(index(), -1)}
                />
                <Control
                  id={`island-module-down-${mod()}`}
                  label="↓"
                  subject={`Move ${MODULE_LABELS[mod()]?.title ?? mod()} down`}
                  disabled={index() === moduleOrder().length - 1}
                  press={() => moveModule(index(), 1)}
                />
              </Option>
            )}
          </Each>
        </View>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Volume and brightness keys"
          note={profile()?.mediaKeyError || (profile()?.needsAccessibility
            ? "Needs permission to control the entire Mac."
            : !islandValues()?.enabled
              ? "Turn on Dynamic Island to use these keys."
              : islandValues()?.media_keys
                ? "Show levels when the island is visible."
                : "Requires full Accessibility access.")}
          configPath={overridePath("island.media_keys")}
        >
          <If when={profile()?.mediaKeyError}>
            <Control id="media-retry" label="Check Again" press={() => refresh("accessibility")} />
          </If>
          <Toggle
            id="media-keys"
            label="Volume and brightness keys"
            checked={!!islandValues()?.media_keys}
            set={v => save("island", "media_keys", v)}
          />
        </Option>
        <Option title="Amp threads" note="Read active threads from the local Amp CLI." configPath={overridePath("island.agents")}>
          <Toggle
            id="agents"
            label="Amp threads"
            checked={!!islandValues()?.agents}
            set={v => save("island", "agents", v)}
          />
        </Option>
        <Option title="Agent sounds" configPath={overridePath("sounds.agents")}>
          <Toggle
            id="sounds"
            label="Agent sounds"
            checked={values()?.sounds?.agents !== false}
            set={v => save("sounds", "agents", v)}
          />
        </Option>
        <WidgetPlacement surface="island" />
      </View>

      <If when={profile()?.needsAccessibility}>
        <Accessibility id="media-access" onGrant={() => refresh("accessibility")} />
      </If>
    </View>
  );
}

export function Switcher() {
  const prefs = () => values()?.switcher;
  const pictures = () => prefs()?.window_pictures !== false;
  const filter = () => prefs()?.hide_apps_without_windows ?? "all";
  const native = () => !pictures() && filter() === "none";
  const note = () => profile()?.switcherError || (!prefs()?.enabled || native()
    ? "macOS handles ⌘Tab."
    : !pictures() && filter() === "finder"
      ? "Bip steps in only when Finder has no windows."
      : "Release ⌘ to switch. Escape cancels.");

  return (
    <View class="gap-3.5">
      <View class={`${cardSurface} px-4 py-1`}>
        <Option title="Use ⌘Tab" note={note()} configPath={overridePath("switcher.enabled")}>
          <If when={profile()?.switcherError}>
            <Control id="switcher-retry" label="Try Again" press={() => refresh("accessibility")} />
          </If>
          <Toggle
            id="switcher-enabled"
            label="Use ⌘Tab"
            checked={!!prefs()?.enabled}
            set={v => save("switcher", "enabled", v)}
          />
        </Option>
        <Option
          title="Window previews"
          note={!pictures()
            ? "Show app icons only."
            : !profile()?.screenAccess
              ? "Icons and titles until Screen Recording is allowed."
              : "Click a preview to focus that window."}
          configPath={overridePath("switcher.window_pictures")}
        >
          <If when={pictures() && prefs()?.enabled && !profile()?.screenAccess}>
            <Control id="switcher-recording" label="Allow Previews" press={() => open("screen-recording")} />
          </If>
          <Toggle
            id="switcher-pictures"
            label="Window previews"
            checked={pictures()}
            set={v => save("switcher", "window_pictures", v)}
          />
        </Option>
        <Option title="Hide apps without windows" configPath={overridePath("switcher.hide_apps_without_windows")}>
          <Choices
            id="switcher-hide"
            options={{ all: "All", finder: "Finder", none: "None" }}
            value={filter()}
            set={v => save("switcher", "hide_apps_without_windows", v)}
          />
        </Option>
      </View>

      <Accessibility
        id="ax"
        onGrant={async () => {
          if (profile()?.switcherError) await refresh("accessibility");
        }}
      />

      <If when={guests().length > 0}>
        <View class="gap-1.5">
          <Text class="px-1 text-[11px] font-medium text-muted-foreground">Extension Window Access</Text>
          <View class={`${cardSurface} px-4 py-1`}>
            <Each of={guests()} key={g => g.name}>
              {guest => (
                <Option title={guest().title} note="Allow this extension to read window titles and focus windows.">
                  <Toggle
                    id={`windows-${guest().name}`}
                    label={`Window access for ${guest().title}`}
                    checked={!!values()?.window_access?.[guest().name]}
                    set={v => save("window_access", guest().name, v)}
                  />
                </Option>
              )}
            </Each>
          </View>
        </View>
      </If>
    </View>
  );
}
