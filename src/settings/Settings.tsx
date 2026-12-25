import { Scroll, Text, View, effect, keymap, type ScrollRef } from "nsh";
import { Window } from "nsh/desktop";
import { Bip } from "bip-native";
import { message, profile, refresh, section } from "../state/profile";
import { Surface } from "../ui";
import { Control } from "../ui/Controls";
import { settingsSize } from "../ui/tokens";
import { Bindings } from "./Bindings";
import { ClipboardSettings, Files, General } from "./General";
import { KeepAwake } from "./KeepAwake";
import { IslandSettings, Switcher } from "./Surfaces";
import { Cards } from "./Widgets";

const sections: Record<string, string> = {
  general: "General", widgets: "Widgets", files: "File Search", hotkeys: "Hotkeys & Aliases",
  links: "Quicklinks", clipboard: "Clipboard", keep_awake: "Keep Awake", island: "Dynamic Island", switcher: "App Switcher",
};
const values = () => profile()?.values;
const open = (id: string) => Bip.provider(id).catch(e => message.set(String(e)));

export function Settings() {
  keymap.bind("mod+w", () => section.set(""), { when: "always" });
  let pane: ScrollRef | undefined;
  effect(() => { if (section()) pane?.scrollTo({ y: 0, animated: false }); });
  return <Surface opaque><View class="flex-1 flex-row" desktop={{ windowDrag: true }}>
    <View class="w-[168px] p-2 border-r border-border gap-1">
      <Text class="px-2 pb-2 text-[14px] text-foreground">Bip Settings</Text>
      <Each of={Object.keys(sections)}>{id => <Control wide id={`settings-${id()}`} label={sections[id()]} selected={section() === id()} press={() => section.set(id())} />}</Each>
      <View class="flex-1" />
      <Control id="config-folder" label="Open config folder" press={() => open("settings")} />
    </View>
    <View class="flex-1 p-4 bg-background">
      <View class="flex-row items-center justify-between pb-2 border-b border-border">
        <Text class="text-[15px] text-foreground">{sections[section()]}</Text>
        <Control id="settings-close" label="Done" press={() => section.set("")} />
      </View>
      <Scroll ref={ref => pane = ref} class="flex-1" contentClass="pr-2"
        testID="settings-pane" accessibilityLabel={sections[section()]} keyboardShouldPersistTaps="always" desktop={{ windowDrag: false }}>
        <If when={section() === "general"}><General /></If>
        <If when={section() === "files"}><Files /></If>
        <If when={section() === "widgets"}><Cards /></If>
        <If when={section() === "hotkeys"}><Bindings links={false} /></If>
        <If when={section() === "links"}><Bindings links /></If>
        <If when={section() === "clipboard"}><ClipboardSettings /></If>
        <If when={section() === "keep_awake"}><KeepAwake /></If>
        <If when={section() === "island"}><IslandSettings /></If>
        <If when={section() === "switcher"}><Switcher /></If>
      </Scroll>
      <If when={message()}><Text class="text-[12px] text-destructive line-clamp-3">{message()}</Text></If>
    </View>
  </View></Surface>;
}

export function SettingsWindow(p: { close: () => void }) {
  return <Window id="settings" title="Bip Settings" kind="normal" open={!!section()} onOpenChange={e => { if (!e.open) p.close(); }}
    onFocusChange={({ focused }) => { if (focused && (section() === "switcher" || (section() === "island" && values()?.island?.media_keys))) void refresh("accessibility"); }}
    defaultSize={settingsSize} defaultPosition="center" restoreBounds closeOnEscape
    resizable={false} maximizable={false} frame="none" transparent>
    <Settings />
  </Window>;
}
