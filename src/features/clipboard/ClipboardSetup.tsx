import { Text, View } from "nsh";
import { capabilities } from "../../state/profile";
import { BackButton, Control, HelpButton, Icon, LensStrip, type LensId } from "../../ui";
import { searchBar } from "../../ui/tokens";
import { CLIPBOARD_SHORTCUTS, type Status } from "./types";

export function ClipboardSetup(p: {
  checking: boolean;
  hasError: boolean;
  status: Status | undefined;
  primary: { id: string; label: string } | undefined;
  back: () => void;
  selectLens?: (lens: LensId) => void;
  onRun: (action: string) => void;
}) {
  const settingsName = () => capabilities().settingsAppName;
  return (
    <View class="flex-1" testID="history-setup" role="region" accessibilityLabel="Clipboard setup">
      <View testID="history-setup-bar" class={searchBar} desktop={{ windowDrag: true }}>
        <If when={!p.selectLens}>
          <View desktop={{ windowDrag: false }}>
            <BackButton id="history-back" back={p.back} />
          </View>
        </If>
        <Icon
          testID="history-setup-icon"
          accessibilityLabel="Clipboard setup icon"
          name="clipboard"
          size={16}
          tone="muted"
        />
        <Text
          testID="history-setup-title"
          class={`flex-1 text-[16px] ${p.checking && p.selectLens ? "text-muted-foreground" : "font-medium text-foreground"}`}
        >
          {p.checking && p.selectLens ? "Search clipboard…" : "Clipboard History"}
        </Text>
      </View>
      <If when={p.selectLens}>
        {select => (
          <View testID="history-lens-container" desktop={{ windowDrag: true }}>
            <LensStrip active="clipboard" select={select()} />
          </View>
        )}
      </If>
      <If when={!p.checking || !p.selectLens} else={<View class="flex-1" />}>
        <View class="flex-1 items-center justify-center px-10">
          <View class="w-full max-w-[360px] items-center gap-2.5">
            <Text class="text-[16px] text-center font-medium text-foreground">
              {p.hasError ? "Couldn’t check clipboard access" : !p.status ? "Checking access…" : !p.status.always_allowed ? "Allow clipboard access" : "Clipboard history is off"}
            </Text>
            <If when={p.status && !p.hasError}>
              <If when={!p.status?.always_allowed}>
                <Text class="text-[13px] text-center text-foreground">
                  {p.primary?.id === "request"
                    ? `Allow one read so Bip appears in ${settingsName()}. Then set Paste from Other Apps to Always Allow.`
                    : `Set Paste from Other Apps to Always Allow for Bip in ${settingsName()}.`}
                </Text>
              </If>
              <Text class="text-[13px] text-center text-secondary-foreground">
                When enabled, Bip saves new copies on this device even when the palette is closed. History isn’t encrypted.
              </Text>
            </If>
            <If when={p.primary}>
              {action => (
                <View class="pt-1">
                  <Control id="history-setup-action" label={action().label} selected press={() => p.onRun(action().id)} />
                </View>
              )}
            </If>
          </View>
        </View>
      </If>
      <View class="px-4 pb-3 flex-row justify-end">
        <HelpButton id="history-help" shortcuts={CLIPBOARD_SHORTCUTS} />
      </View>
    </View>
  );
}
