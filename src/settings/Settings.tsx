import { Scroll, Storage, Text, View, computed, effect, signal, type ScrollRef } from "nsh";
import { Button, Input } from "nsh/base";
import { Window, displays } from "nsh/desktop";
import { Bip } from "bip-native";
import { capabilities, configPathFor, message, profile, refresh, section, type DisplayLike } from "../state/profile";
import { ConfigGear, IconButton } from "../ui/Controls";
import { Icon, type IconName } from "../ui/Icons";
import { settingsSize } from "../ui/tokens";
import { Bindings, HotkeysHeaderActions, clearRecording, commandEditorTarget, recordingShortcut, resetHotkeysView } from "./Bindings";
import { ExtensionsHeaderActions, ExtensionsSettings } from "./Extensions";
import { ClipboardSettings, Files, General } from "./General";
import { KeepAwake } from "./KeepAwake";
import { Permissions } from "./Permissions";
import { IslandSettings, Switcher } from "./Surfaces";
import { Cards, WidgetsHeaderAction } from "./Widgets";

export const SETTINGS_POSITION_KEY = "bip.settings.position";

export function parseSettingsPosition(raw: string | null | undefined): { x: number; y: number } | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as { x?: unknown; y?: unknown };
    if (
      parsed
      && typeof parsed.x === "number"
      && typeof parsed.y === "number"
      && Number.isFinite(parsed.x)
      && Number.isFinite(parsed.y)
    ) {
      return { x: parsed.x, y: parsed.y };
    }
  } catch {
    // Ignore malformed stored coordinates.
  }
  return null;
}

export function clampSettingsOrigin(
  saved: { x: number; y: number } | null | undefined,
  allDisplays: readonly DisplayLike[],
  windowSize: { width: number; height: number } = settingsSize,
): { x: number; y: number } | "center" {
  if (!saved || !Number.isFinite(saved.x) || !Number.isFinite(saved.y) || !allDisplays.length) {
    return "center";
  }
  const cx = saved.x + windowSize.width / 2;
  const cy = saved.y + windowSize.height / 2;
  const targetDisplay =
    allDisplays.find(d => {
      const { origin, size } = d.visibleBounds;
      return cx >= origin.x && cx <= origin.x + size.width && cy >= origin.y && cy <= origin.y + size.height;
    })
    ?? allDisplays.find(d => {
      const { origin, size } = d.bounds;
      return cx >= origin.x && cx <= origin.x + size.width && cy >= origin.y && cy <= origin.y + size.height;
    })
    ?? allDisplays.find(d => d.primary)
    ?? allDisplays[0];
  const area = targetDisplay.visibleBounds;
  const minX = area.origin.x;
  const maxX = Math.max(area.origin.x, area.origin.x + area.size.width - windowSize.width);
  const minY = area.origin.y;
  const maxY = Math.max(area.origin.y, area.origin.y + area.size.height - windowSize.height);
  return {
    x: Math.round(Math.min(Math.max(saved.x, minX), maxX)),
    y: Math.round(Math.min(Math.max(saved.y, minY), maxY)),
  };
}

type SectionMeta = {
  id: string;
  label: string;
  icon: IconName;
  keywords: string;
};

const SECTIONS: readonly SectionMeta[] = [
  { id: "general", label: "General", icon: "sliders", keywords: "general login currency web search audio mixer discord teams headphones updates automatic reopen resume" },
  { id: "permissions", label: "Permissions", icon: "lock", keywords: "accessibility screen recording audio capture clipboard pasteboard onboarding grant privacy" },
  { id: "hotkeys", label: "Hotkeys", icon: "keyboard", keywords: "hotkeys shortcuts bindings aliases toggle spotlight" },
  { id: "keep_awake", label: "Keep Awake", icon: "coffee", keywords: "keep awake power lid sleep battery thermal pointer" },
  { id: "files", label: "Files", icon: "folder", keywords: "file search folders roots hidden finder" },
  { id: "clipboard", label: "Clipboard", icon: "clipboard", keywords: "clipboard history retention storage" },
  { id: "island", label: "Dynamic Island", icon: "sparkles", keywords: "dynamic island notch tiles modules extensions shelf servers media hud haptics" },
  { id: "switcher", label: "App Switcher", icon: "grid", keywords: "app switcher cmd tab window previews accessibility" },
  { id: "widgets", label: "Widgets", icon: "palette", keywords: "widgets launcher cards layout tiles grid" },
  { id: "extensions", label: "Extensions", icon: "puzzle", keywords: "extensions plugins install update delete verify reload logs settings version running" },
  { id: "links", label: "Quicklinks", icon: "link", keywords: "quicklinks site shortcuts urls" },
] as const;

const values = () => profile()?.values;
const open = (id: string) => Bip.provider(id).catch(e => message.set(String(e)));

function selectSection(id: string) {
  clearRecording();
  resetHotkeysView();
  section.set(id);
}

export function Settings() {
  const filter = signal("");
  let pane: ScrollRef | undefined;
  const editingCommand = () => section() === "hotkeys" && commandEditorTarget() !== null;
  const currentPage = () => editingCommand() ? "command-editor" : section();
  effect(() => {
    if (currentPage()) pane?.scrollTo({ y: 0, animated: false });
  });

  const supportedSections = () => {
    const caps = capabilities();
    return SECTIONS.filter(item => {
      if (item.id === "switcher" && !caps.supportsSwitcher) return false;
      if (item.id === "island" && !caps.supportsIsland) return false;
      if (item.id === "permissions" && !caps.supportsPermissionsPane) return false;
      return true;
    });
  };

  const matchSections = (raw: string) => {
    const base = supportedSections();
    const q = raw.trim().toLowerCase();
    if (!q) return base;
    return base.filter(item => item.label.toLowerCase().includes(q) || item.keywords.includes(q));
  };

  const visibleSections = () => matchSections(filter());

  function updateFilter(next: string) {
    filter.set(next);
    const q = next.trim();
    if (!q) return;
    const matches = matchSections(q);
    if (matches.length > 0 && !matches.some(item => item.id === section())) {
      selectSection(matches[0].id);
    }
  }

  const activeMeta = () => SECTIONS.find(item => item.id === section()) ?? SECTIONS[0];

  return (
    <View class="flex-1 bg-background">
      <View class="flex-1 flex-row" desktop={{ windowDrag: true }}>
        <View testID="settings-sidebar" role="navigation" accessibilityLabel="Settings navigation" class="w-[216px] bg-sidebar border-r border-sidebar-border px-3 py-4 gap-2.5">
          <View class="h-8 px-2.5 rounded-[8px] bg-input border border-divider flex-row items-center gap-2" desktop={{ windowDrag: false }}>
            <Icon name="search" size={13} tone="muted" />
            <Input
              testID="settings-search"
              accessibilityLabel="Search settings"
              placeholder="Search settings"
              value={filter()}
              onChange={e => updateFilter(e.value)}
              onSubmit={() => {
                const first = visibleSections()[0];
                if (first) selectSection(first.id);
              }}
              class="flex-1 h-full text-[12px] text-foreground placeholder:text-muted-foreground"
            />
            <If when={filter()}>
              <IconButton id="settings-search-clear" label="Clear settings search" icon="x" size={12} class="size-5" press={() => updateFilter("")} />
            </If>
          </View>
          <View class="flex-1 gap-0.5" desktop={{ windowDrag: false }}>
            <Each of={visibleSections()}>
              {item => {
                const active = () => section() === item().id;
                return (
                  <Button
                    testID={`settings-${item().id}`}
                    accessibilityLabel={item().label}
                    selected={active()}
                    onPress={() => selectSection(item().id)}
                    class={`h-8 px-2.5 rounded-[8px] flex-row items-center gap-2.5 border border-transparent focus-visible:border-ring active:bg-sidebar-accent ${
                      active() ? "bg-sidebar-accent" : "hover:bg-sidebar-accent/60"
                    }`}
                  >
                    <Icon name={item().icon} size={14} tone={active() ? "foreground" : "muted"} />
                    <Text class={`flex-1 text-[13px] line-clamp-1 ${active() ? "text-sidebar-accent-foreground font-medium" : "text-secondary-foreground"}`}>
                      {item().label}
                    </Text>
                  </Button>
                );
              }}
            </Each>
            <If when={visibleSections().length === 0}>
              <View testID="settings-search-empty" role="status" accessibilityLabel="No matching settings" class="px-2.5 py-2">
                <Text class="text-[12px] text-muted-foreground">No matching settings</Text>
              </View>
            </If>
          </View>
        </View>

        <View class="flex-1 bg-background pl-6 pr-4 pt-4 gap-3">
          <If when={!editingCommand()}>
            <View testID="settings-header" class="h-8 pr-2 flex-row items-center justify-between gap-3">
              <Text testID="settings-title" class="text-[18px] font-semibold text-foreground">
                {activeMeta().label}
              </Text>
              <View class="flex-row items-center gap-2" desktop={{ windowDrag: false }}>
                <If when={section() === "widgets"}>
                  <Text class="text-[12px] text-secondary-foreground">Show in launcher</Text>
                  <WidgetsHeaderAction />
                </If>
                <If when={section() === "hotkeys"}><HotkeysHeaderActions /></If>
                <If when={section() === "extensions"}><ExtensionsHeaderActions /></If>
                <If when={section() !== "widgets" && section() !== "extensions" && section() !== "hotkeys"}>
                  <ConfigGear
                    id="settings-config-gear"
                    path={configPathFor("config.toml")}
                    press={() => open("settings")}
                  />
                </If>
              </View>
            </View>
          </If>

          <Scroll
            ref={ref => { pane = ref; }}
            class="flex-1"
            contentClass="pr-2 pb-5"
            testID="settings-pane"
            accessibilityLabel={activeMeta().label}
            keyboardShouldPersistTaps="always"
            desktop={{ windowDrag: false }}
          >
            <If when={section() === "general"}><General /></If>
            <If when={section() === "permissions"}><Permissions /></If>
            <If when={section() === "files"}><Files /></If>
            <If when={section() === "widgets"}><Cards /></If>
            <If when={section() === "extensions"}><ExtensionsSettings /></If>
            <If when={section() === "hotkeys"}><Bindings links={false} /></If>
            <If when={section() === "links"}><Bindings links /></If>
            <If when={section() === "clipboard"}><ClipboardSettings /></If>
            <If when={section() === "keep_awake"}><KeepAwake /></If>
            <If when={section() === "island"}><IslandSettings /></If>
            <If when={section() === "switcher"}><Switcher /></If>
          </Scroll>

          <If when={message()}>
            <Text role="alert" class="pr-2 pb-4 text-[12px] text-destructive line-clamp-3">{message()}</Text>
          </If>
        </View>
      </View>
    </View>
  );
}

export function SettingsWindow(p: { close: () => void }) {
  let savedOrigin: { x: number; y: number } | null = null;
  let lastOrigin: { x: number; y: number } | null = null;

  const persistOrigin = (origin: { x: number; y: number } | null | undefined) => {
    if (!origin || !Number.isFinite(origin.x) || !Number.isFinite(origin.y)) return;
    const rounded = { x: Math.round(origin.x), y: Math.round(origin.y) };
    savedOrigin = rounded;
    lastOrigin = rounded;
    void Storage.setItem(SETTINGS_POSITION_KEY, JSON.stringify(rounded)).catch(() => {});
  };

  async function restoreSavedOrigin() {
    try {
      const raw = await Storage.getItem(SETTINGS_POSITION_KEY);
      const parsed = parseSettingsPosition(raw) ?? savedOrigin;
      if (!parsed || !section()) return;
      savedOrigin = parsed;
      const clamped = clampSettingsOrigin(parsed, displays(), settingsSize);
      if (clamped !== "center") {
        Window.get("settings")?.setBounds({ origin: clamped });
      }
    } catch {
      // Fall back to default centered placement if storage is unavailable.
    }
  }

  void Storage.getItem(SETTINGS_POSITION_KEY)
    .then(raw => {
      const parsed = parseSettingsPosition(raw);
      if (parsed) savedOrigin = parsed;
    })
    .catch(() => {});

  const isOpen = computed(() => Boolean(section()));
  effect(() => {
    if (!isOpen()) return;
    void restoreSavedOrigin();
  });

  return (
    <Window
      id="settings"
      title="Bip Settings"
      kind="normal"
      smoothWheel
      open={!!section()}
      onBoundsChange={({ bounds }) => {
        persistOrigin(bounds.origin);
      }}
      onOpenChange={e => {
        if (!e.open) {
          persistOrigin(Window.get("settings")?.state()?.bounds.origin ?? lastOrigin);
          clearRecording();
          resetHotkeysView();
          p.close();
        }
      }}
      onFocusChange={({ focused }) => {
        if (!focused) return;
        if (section() === "permissions") {
          void refresh("accessibility");
          void refresh("config");
        } else if (section() === "switcher" || (section() === "island" && values()?.island?.media_keys)) {
          void refresh("accessibility");
        }
      }}
      defaultSize={settingsSize}
      defaultPosition={clampSettingsOrigin(savedOrigin, displays(), settingsSize)}
      closeOnEscape={!recordingShortcut()}
      closeOnBlur={false}
    >
      <Settings />
    </Window>
  );
}
