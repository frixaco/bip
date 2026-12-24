import { View } from "nsh";
import { Bip } from "bip-native";
import { guests, message, profile, refresh, save } from "../state/profile";
import { Choices, Control, Option, Toggle } from "../ui/Controls";
import { Accessibility } from "./Accessibility";
import { WidgetPlacement } from "./Widgets";

const values = () => profile()?.values;
const open = (id: string) => Bip.provider(id).catch(e => message.set(String(e)));

export function IslandSettings() {
  return <>
    <Option title="Show Dynamic Island" note="Keep this off while another notch utility is running."><Toggle id="enable-island" label="Show Dynamic Island" checked={!!values()?.island?.enabled} set={v => save("island", "enabled", v)} /></Option>
    <Option title="Open on"><Choices id="island-open" options={{ hover: "Hover", click: "Click" }} value={values()?.island?.open_on ?? "hover"} set={v => save("island", "open_on", v)} /></Option>
    <Option title="Trackpad feedback"><Toggle id="haptics" label="Trackpad feedback" checked={values()?.island?.haptics !== false} set={v => save("island", "haptics", v)} /></Option>
    <Option title="Full-screen apps"><Choices id="fullscreen" options={{ hide: "Hide", show: "Show" }} value={values()?.island?.full_screen ?? "hide"} set={v => save("island", "full_screen", v)} /></Option>
    <Option title="Volume and brightness keys" note={profile()?.mediaKeyError || (profile()?.needsAccessibility ?
      "Needs permission to control the entire Mac." : !values()?.island?.enabled ? "Turn on Dynamic Island to use these keys." :
      values()?.island?.media_keys ? "Show levels when the island is visible." : "Requires full Accessibility access.")}>
      <If when={profile()?.mediaKeyError}>
        <Control id="media-retry" label="Check Again" press={() => refresh("accessibility")} />
      </If>
      <Toggle id="media-keys" label="Volume and brightness keys" checked={!!values()?.island?.media_keys} set={v => save("island", "media_keys", v)} />
    </Option>
    <If when={profile()?.needsAccessibility}><Accessibility id="media-access" onGrant={() => refresh("accessibility")} /></If>
    <Option title="Amp threads" note="Read active threads from the local Amp CLI."><Toggle id="agents" label="Amp threads" checked={!!values()?.island?.agents} set={v => save("island", "agents", v)} /></Option>
    <Option title="Agent sounds"><Toggle id="sounds" label="Agent sounds" checked={values()?.sounds?.agents !== false} set={v => save("sounds", "agents", v)} /></Option>
    <WidgetPlacement surface="island" />
  </>;
}

export function Switcher() {
  const prefs = () => values()?.switcher;
  const pictures = () => prefs()?.window_pictures !== false;
  const filter = () => prefs()?.hide_apps_without_windows ?? "all";
  const native = () => !pictures() && filter() === "none";
  const note = () => profile()?.switcherError || (!prefs()?.enabled || native() ? "macOS handles ⌘Tab." :
    !pictures() && filter() === "finder" ? "Bip steps in only when Finder has no windows." : "Release ⌘ to switch. Escape cancels.");
  return <View>
    <Option title="Use ⌘Tab" note={note()}>
      <If when={profile()?.switcherError}><Control id="switcher-retry" label="Try Again" press={() => refresh("accessibility")} /></If>
      <Toggle id="switcher-enabled" label="Use ⌘Tab" checked={!!prefs()?.enabled} set={v => save("switcher", "enabled", v)} />
    </Option>
    <Option title="Window previews" note={!pictures() ? "Show app icons only." : !profile()?.screenAccess ? "Icons and titles until Screen Recording is allowed." : "Click a preview to focus that window."}>
      <If when={pictures() && prefs()?.enabled && !profile()?.screenAccess}>
        <Control id="switcher-recording" label="Allow Previews" press={() => open("screen-recording")} />
      </If>
      <Toggle id="switcher-pictures" label="Window previews" checked={pictures()} set={v => save("switcher", "window_pictures", v)} />
    </Option>
    <Option title="Hide apps without windows">
      <Choices id="switcher-hide" options={{ all: "All", finder: "Finder", none: "None" }} value={filter()} set={v => save("switcher", "hide_apps_without_windows", v)} />
    </Option>
    <Accessibility id="ax" onGrant={async () => { if (profile()?.switcherError) await refresh("accessibility"); }} />
    <Each of={guests()} key={g => g.name}>{guest => (
      <Option title={guest().title} note="Allow this extension to read window titles and focus windows.">
        <Toggle id={`windows-${guest().name}`} label={`Window access for ${guest().title}`} checked={!!values()?.window_access?.[guest().name]} set={v => save("window_access", guest().name, v)} />
      </Option>
    )}</Each>
  </View>;
}
