import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import {
  ActionPanel,
  Chip,
  Choices,
  ConfigGear,
  Control,
  DialogBox,
  Dropdown,
  HelpButton,
  HudPill,
  Icon,
  IconButton,
  LensStrip,
  Option,
  Ring,
  Toast,
  Toggle,
  VolumeSlider,
  type LensId,
} from "../src/ui";

mount(() => {
  const lens = signal<LensId>("all");
  const enabled = signal(false);
  const output = signal<string | null>("speakers");
  const volume = signal(80);
  const choice = signal("a");
  const showActions = signal(false);
  const showEmptyActions = signal(false);
  const lastAction = signal("");
  const showDialog = signal(false);
  const toastVisible = signal(true);
  const helpEvents = signal(0);
  const volumeMuted = signal(false);

  const actionItems = [
    { id: "open", label: "Open", shortcut: "enter" },
    { id: "trash", label: "Move to Trash", shortcut: "ctrl+x" },
    { id: "copy", label: "Copy Answer", shortcut: "mod+c" },
    { id: "copy-raw", label: "Copy Unformatted", shortcut: "alt+mod+c" },
    { id: "quick-look", label: "Quick Look", shortcut: "mod+y" },
    { id: "delete-all", label: "Delete All", shortcut: "shift+ctrl+x" },
    { id: "pin", label: "Pin Item", shortcut: "mod+p" },
    { id: "clear-history", label: "Clear History", shortcut: "shift+mod+backspace" },
  ];

  return (
    <Window id="main" title="UI Primitives">
      <View class="flex-1 bg-background p-4 gap-3">
        <LensStrip active={lens()} select={lens.set} />
        <Text testID="active-lens">{`Active lens: ${lens()}`}</Text>

        <View class="flex-row items-center gap-3">
          <Icon name="search" size={16} tone="foreground" testID="icon-search" />
          <Icon name="coffee" size={16} tone="primary" testID="icon-coffee" />
          <Icon name="trash" size={16} tone="destructive" testID="icon-trash" />
          <Ring percent={72} size={36} strokeWidth={3} tone="primary" label="72%" testID="ring-quota" />
          <Ring percent={12} size={32} strokeWidth={3} tone="destructive" testID="ring-low" />
          <Ring percent={0} size={24} strokeWidth={2} tone="secondary" label="0%" testID="ring-zero" />
          <Ring percent={150} size={24} strokeWidth={2} tone="foreground" testID="ring-over" />
          <Ring percent={-25} size={24} strokeWidth={2} tone="primary" testID="ring-negative" />
          <Ring percent={Number.NaN} size={6} strokeWidth={4} tone="muted" testID="ring-tiny-nan" />
          <Ring percent={50} size={0} strokeWidth={3} tone="primary" testID="ring-empty-size" />
          <Chip id="chip-tag" label="Boost" icon="volume-boost" tone="primary" />
          <IconButton id="icon-btn-refresh" icon="refresh" label="Refresh" press={() => lastAction.set("refreshed")} />
        </View>

        <Option title="Resume search" note="Restores recent query" configPath="~/.config/bip/config.toml">
          <Toggle id="toggle-demo" label="Enable feature" checked={enabled()} set={enabled.set} />
        </Option>
        <Text testID="toggle-state">{`Toggle: ${enabled() ? "on" : "off"}`}</Text>

        <View class="flex-row items-center gap-3">
          <Dropdown
            id="output-dropdown"
            label="Output device"
            value={output()}
            set={output.set}
            options={[
              { value: "speakers", label: "MacBook Speakers" },
              { value: "airpods", label: "AirPods Pro" },
              { value: "studio", label: "Studio Display" },
            ]}
          />
          <Text testID="dropdown-value">{`Output: ${output()}`}</Text>
          <Choices id="seg" options={{ a: "Alpha", b: "Beta" }} value={choice()} set={choice.set} />
        </View>

        <View class="flex-row items-center gap-2">
          <VolumeSlider id="vol-slider" label="App volume" value={volume()} set={volume.set} max={200} muted={volumeMuted()} />
          <Control id="boost-btn" label="Set 150%" press={() => volume.set(150)} />
          <Control id="normal-btn" label="Set 60%" press={() => volume.set(60)} />
          <Control id="nan-btn" label="Set NaN" press={() => volume.set(Number.NaN)} />
          <Control id="mute-btn" label="Toggle Mute" press={() => volumeMuted.set(!volumeMuted())} />
        </View>

        <View class="flex-row items-center gap-2">
          <ConfigGear id="gear-standalone" path="~/.config/bip/hosts/mac.toml" delay={0} />
          <Control id="open-actions" label="Open Actions" press={() => showActions.set(true)} />
          <Control id="open-empty-actions" label="Empty Actions" press={() => showEmptyActions.set(true)} />
          <Control id="open-dialog" label="Open Dialog" press={() => showDialog.set(true)} />
          <HudPill id="hud-demo" icon="check" message="Copied" />
          <Text testID="last-action">{`Last: ${lastAction()}`}</Text>
        </View>

        <If when={toastVisible()}>
          <Toast
            id="toast-demo"
            icon="info"
            message="Config reloaded"
            actionLabel="Undo"
            onAction={() => lastAction.set("toast-undo")}
            onDismiss={() => toastVisible.set(false)}
          />
        </If>

        <View class="flex-1" />

        <View class="flex-row items-center justify-end gap-2">
          <Text testID="help-events">{`Help events: ${helpEvents()}`}</Text>
          <HelpButton id="help-btn" onOpenChange={() => helpEvents.set(helpEvents() + 1)} />
        </View>

        <If when={showActions()}>
          <ActionPanel
            items={actionItems}
            close={() => showActions.set(false)}
            run={id => {
              lastAction.set(id);
              showActions.set(false);
            }}
          />
        </If>

        <If when={showEmptyActions()}>
          <ActionPanel
            items={[]}
            close={() => showEmptyActions.set(false)}
            run={() => showEmptyActions.set(false)}
          />
        </If>

        <DialogBox
          id="confirm-dialog"
          open={showDialog()}
          title="Run Script?"
          description="This action runs an external command."
          destructive
          onClose={() => showDialog.set(false)}
          actions={
            <>
              <Control id="dialog-cancel" label="Cancel" press={() => showDialog.set(false)} />
              <Control id="dialog-confirm" label="Run Once" press={() => { lastAction.set("confirmed"); showDialog.set(false); }} />
            </>
          }
        />
      </View>
    </Window>
  );
});
