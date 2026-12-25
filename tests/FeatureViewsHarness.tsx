import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { History } from "../src/features/clipboard";
import { Emoji } from "../src/features/emoji";
import { Mixer } from "../src/features/mixer";
import { Cleaning } from "../src/features/cleaning";
import { ManageExtensions } from "../src/features/extensions";
import { profile } from "../src/state/profile";
import { Control } from "../src/ui";

type Tab = "clipboard" | "emoji" | "mixer" | "cleaning" | "extensions";

mount(() => {
  const tab = signal<Tab>("clipboard");
  const lastEvent = signal("");
  const cleaningOpen = signal(false);

  // Seed a minimal profile for ManageExtensions & Mixer opt-in tests.
  profile.set({
    files: false,
    sites: {},
    currency: "USD",
    bindings: [],
    sources: {},
    values: {},
  });

  return (
    <>
      <Window id="main" title="Feature Views Harness">
        <View class="flex-1 bg-background">
          <View class="flex-row items-center gap-1.5 px-3 py-1.5 border-b border-divider">
            <Control id="tab-clipboard" label="Clipboard" selected={tab() === "clipboard"} press={() => { cleaningOpen.set(false); tab.set("clipboard"); }} />
            <Control id="tab-emoji" label="Emoji" selected={tab() === "emoji"} press={() => { cleaningOpen.set(false); tab.set("emoji"); }} />
            <Control id="tab-mixer" label="Mixer" selected={tab() === "mixer"} press={() => { cleaningOpen.set(false); tab.set("mixer"); }} />
            <Control id="tab-cleaning" label="Cleaning" selected={tab() === "cleaning"} press={() => { tab.set("cleaning"); cleaningOpen.set(true); }} />
            <Control id="tab-extensions" label="Extensions" selected={tab() === "extensions"} press={() => { cleaningOpen.set(false); tab.set("extensions"); }} />
            <Text testID="harness-event" class="ml-auto text-[11px] text-muted-foreground">{lastEvent()}</Text>
          </View>

          <If when={tab() === "clipboard"}>
            <History
              back={() => lastEvent.set("clipboard:back")}
              hide={() => lastEvent.set("clipboard:hide")}
              settings={() => lastEvent.set("clipboard:settings")}
            />
          </If>

          <If when={tab() === "emoji"}>
            <Emoji
              back={() => lastEvent.set("emoji:back")}
              hide={() => lastEvent.set("emoji:hide")}
              settings={() => lastEvent.set("emoji:settings")}
            />
          </If>

          <If when={tab() === "mixer"}>
            <Mixer back={() => lastEvent.set("mixer:back")} />
          </If>

          <If when={tab() === "extensions"}>
            <ManageExtensions
              onOpen={cmd => lastEvent.set(`ext:open:${cmd}`)}
              onChange={() => { lastEvent.set("ext:changed"); }}
            />
          </If>
        </View>
      </Window>

      <If when={cleaningOpen()}>
        <Cleaning
          close={warning => {
            cleaningOpen.set(false);
            lastEvent.set(warning ? `cleaning:closed:${warning}` : "cleaning:closed");
          }}
        />
      </If>
    </>
  );
});
