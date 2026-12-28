import { Text, View } from "nsh";
import { capabilities } from "../../state/profile";
import { BackButton, Control, HelpButton, Icon, LensStrip, type LensId } from "../../ui";
import { cardSurface, searchBar } from "../../ui/tokens";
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
          name={p.checking && p.selectLens ? "search" : "clipboard"}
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
          <View class={`w-full max-w-[440px] ${cardSurface} p-6 items-center gap-3`}>
            <Icon name="clipboard" size={24} tone="muted" />
            <Text class="text-[16px] text-center font-medium text-foreground">
              {p.hasError ? "Couldn’t check clipboard access" : !p.status ? "Checking access…" : "Clipboard history is off"}
            </Text>
            <If when={p.status && !p.hasError}>
              <Text class="text-[12px] text-center text-secondary-foreground">
                Once enabled, Bip saves future copies locally, even when the palette is closed. History isn’t encrypted.
              </Text>
              <If when={!p.status?.always_allowed}>
                <Text class="text-[12px] text-center text-foreground">
                  {p.primary?.id === "request"
                    ? `Allow one clipboard read so ${settingsName()} lists Bip, then set Paste from Other Apps to Always Allow.`
                    : `Set Paste from Other Apps to Always Allow for Bip in ${settingsName()}.`}
                </Text>
              </If>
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
