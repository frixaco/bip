import { Text, View } from "nsh";
import { Bip } from "bip-native";
import { capabilities, configPathFor, extensionWidgets, guests, message, profile, refresh, save } from "../state/profile";
import { Choices, Control, IconButton, Option, Toggle } from "../ui/Controls";
import { cardSurface } from "../ui/tokens";
import { Accessibility } from "./Accessibility";

const values = () => profile()?.values;
const islandValues = () => values()?.island;
const open = (id: string) => Bip.provider(id).catch(e => message.set(String(e)));

const overridePath = (key: string) => {
  const src = profile()?.sources?.[key];
  return src && src !== "config.toml" ? configPathFor(src) : undefined;
};

const DEFAULT_MODULES = ["ai-usage/limits", "servers", "shelf"] as const;

type IslandTileOption = {
  id: string;
  title: string;
  note: string;
};

const BUILTIN_TILES: readonly IslandTileOption[] = [
  { id: "servers", title: "Dev Servers", note: "Half width" },
  { id: "shelf", title: "File Shelf", note: "Full width" },
];

export function IslandSettings() {
  const availableTiles = (): IslandTileOption[] => [
    ...BUILTIN_TILES,
    ...extensionWidgets("island").map(w => ({
      id: w.id,
      title: w.title,
      note: w.islandSize === "full" ? "Full width" : "Half width",
    })),
  ];

  const activeTiles = (): IslandTileOption[] => {
    const available = availableTiles();
    const byId = new Map(available.map(tile => [tile.id, tile]));
    const configured = islandValues()?.modules ?? [...DEFAULT_MODULES];
    const seen = new Set<string>();
    const active: IslandTileOption[] = [];
    for (const id of configured) {
      if (seen.has(id)) continue;
      if (id === "servers" && islandValues()?.show_servers === false) continue;
      if (id === "shelf" && islandValues()?.show_shelf === false) continue;
      const tile = byId.get(id);
      if (!tile) continue;
      seen.add(id);
      active.push(tile);
    }
    return active;
  };

  const inactiveTiles = (): IslandTileOption[] => {
    const activeIds = new Set(activeTiles().map(tile => tile.id));
    return availableTiles().filter(tile => !activeIds.has(tile.id));
  };

  function moveTile(index: number, delta: number) {
    const order = activeTiles().map(tile => tile.id);
    const nextIndex = index + delta;
    if (index < 0 || index >= order.length || nextIndex < 0 || nextIndex >= order.length) return;
    [order[index], order[nextIndex]] = [order[nextIndex], order[index]];
    void save("island", "modules", order);
  }

  function toggleTile(id: string, enabled: boolean) {
    const current = activeTiles().map(tile => tile.id);
    const next = enabled
      ? (current.includes(id) ? current : [...current, id])
      : current.filter(item => item !== id);
    if (id === "servers") void save("island", "show_servers", enabled);
    if (id === "shelf") void save("island", "show_shelf", enabled);
    void save("island", "modules", next);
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
        <If when={capabilities().supportsHaptics}>
          <Option title="Trackpad feedback" configPath={overridePath("island.haptics")}>
            <Toggle
              id="haptics"
              label="Trackpad feedback"
              checked={islandValues()?.haptics !== false}
              set={v => save("island", "haptics", v)}
            />
          </Option>
        </If>
        <Option title="Full-screen apps" configPath={overridePath("island.full_screen")} last>
          <Choices
            id="fullscreen"
            options={{ hide: "Hide", show: "Show" }}
            value={islandValues()?.full_screen ?? "hide"}
            set={v => save("island", "full_screen", v)}
          />
        </Option>
      </View>

      <View class="gap-1.5">
        <Text class="px-1 text-[12px] font-medium text-secondary-foreground">Indicators</Text>
        <View class={`${cardSurface} px-4 py-1`}>
          <Option
            title="Keep Awake pill"
            note="Show the timer when the island is closed."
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
            title="Volume & brightness HUD"
            note="Briefly show the level when it changes."
            configPath={overridePath("island.show_media_hud")}
            last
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
        <Text class="px-1 text-[12px] font-medium text-secondary-foreground">Tiles</Text>
        <View class={`${cardSurface} px-4 py-1`}>
          <Each of={activeTiles()} key={tile => tile.id}>
            {(tile, index) => (
              <Option
                title={tile().title}
                note={tile().note}
                configPath={index() === 0 ? overridePath("island.modules") : undefined}
                last={inactiveTiles().length === 0 && index() === activeTiles().length - 1}
              >
                <If when={activeTiles().length > 1}>
                  <View class="flex-row items-center rounded-[8px] bg-secondary border border-divider">
                    <IconButton
                      id={`island-tile-up-${tile().id}`}
                      icon="arrow-up"
                      label={`Move ${tile().title} up`}
                      disabled={index() === 0}
                      press={() => moveTile(index(), -1)}
                    />
                    <IconButton
                      id={`island-tile-down-${tile().id}`}
                      icon="arrow-up"
                      class="rotate-180"
                      label={`Move ${tile().title} down`}
                      disabled={index() === activeTiles().length - 1}
                      press={() => moveTile(index(), 1)}
                    />
                  </View>
                </If>
                <Toggle
                  id={`island-tile-toggle-${tile().id}`}
                  label={tile().title}
                  checked
                  set={v => toggleTile(tile().id, v)}
                />
              </Option>
            )}
          </Each>
          <Each of={inactiveTiles()} key={tile => tile.id}>
            {(tile, index) => (
              <Option title={tile().title} note={tile().note} last={index() === inactiveTiles().length - 1}>
                <Toggle
                  id={`island-tile-toggle-${tile().id}`}
                  label={tile().title}
                  checked={false}
                  set={v => toggleTile(tile().id, v)}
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
            ? "Requires full Accessibility access to control this Mac."
            : !islandValues()?.enabled
              ? "Turn on Dynamic Island to let Bip handle these keys."
              : islandValues()?.media_keys
                ? "Bip handles these keys while the island is visible."
                : "Let Bip handle these keys while the island is visible.")}
          configPath={overridePath("island.media_keys")}
          last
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
      </View>

      <If when={profile()?.needsAccessibility && capabilities().supportsAccessibilityPrompt}>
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
        <Option title="Hide apps without windows" configPath={overridePath("switcher.hide_apps_without_windows")} last>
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
          <Text class="px-1 text-[12px] font-medium text-secondary-foreground">Extension Window Access</Text>
          <Text class="px-1 text-[12px] text-muted-foreground">Allow these extensions to read window titles and focus windows.</Text>
          <View class={`${cardSurface} px-4 py-1`}>
            <Each of={guests()} key={g => g.name}>
              {(guest, index) => (
                <Option
                  title={guest().title}
                  last={index() === guests().length - 1}
                >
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
