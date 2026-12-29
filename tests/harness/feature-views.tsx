import { Storage, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { History } from "../../src/features/clipboard";
import { Emoji } from "../../src/features/emoji";
import { Mixer } from "../../src/features/mixer";
import { Cleaning } from "../../src/features/cleaning";
import { ManageExtensions } from "../../src/features/extensions";
import { profile } from "../../src/state/profile";
import { Control } from "../../src/ui";

export type HarnessTab = "clipboard" | "emoji" | "mixer" | "cleaning" | "extensions";

const VALID_TABS = new Set<string>(["clipboard", "emoji", "mixer", "cleaning", "extensions"]);

export function FeatureViewsHarness(p: { initialTab?: HarnessTab } = {}) {
  const tab = signal<HarnessTab | null>(p.initialTab ?? null);
  const lastEvent = signal("");
  const cleaningOpen = signal(p.initialTab === "cleaning");

  if (!p.initialTab) {
    void Storage.getItem("harness.tab")
      .then(raw => {
        if (tab() !== null) return;
        const chosen: HarnessTab = raw && VALID_TABS.has(raw) ? (raw as HarnessTab) : "clipboard";
        if (chosen === "cleaning") cleaningOpen.set(true);
        tab.set(chosen);
      })
      .catch(() => {
        if (tab() === null) tab.set("clipboard");
      });
  }

  profile.set({
    files: false,
    sites: {},
    currency: "USD",
    bindings: [],
    sources: {},
    values: {},
  });

  function selectTab(next: HarnessTab) {
    cleaningOpen.set(next === "cleaning");
    tab.set(next);
  }

  return (
    <>
      <Window id="main" title="Feature Views Harness">
        <View class="flex-1 bg-background">
          <View class="flex-row items-center gap-1.5 px-3 py-1.5 border-b border-divider">
            <Control id="tab-clipboard" label="Tab Clipboard" selected={tab() === "clipboard"} press={() => selectTab("clipboard")} />
            <Control id="tab-emoji" label="Tab Emoji" selected={tab() === "emoji"} press={() => selectTab("emoji")} />
            <Control id="tab-mixer" label="Tab Mixer" selected={tab() === "mixer"} press={() => selectTab("mixer")} />
            <Control id="tab-cleaning" label="Tab Cleaning" selected={tab() === "cleaning"} press={() => selectTab("cleaning")} />
            <Control id="tab-extensions" label="Tab Extensions" selected={tab() === "extensions"} press={() => selectTab("extensions")} />
            <Text role="status" accessibilityLabel="Harness event" class="ml-auto text-[11px] text-muted-foreground">
              {lastEvent()}
            </Text>
          </View>

          <If when={tab() === "clipboard"}>
            <History
              back={() => lastEvent.set("clipboard:back")}
              hide={() => lastEvent.set("clipboard:hide")}
              show={() => lastEvent.set("clipboard:show")}
              settings={() => lastEvent.set("clipboard:settings")}
            />
          </If>

          <If when={tab() === "emoji"}>
            <Emoji
              back={() => lastEvent.set("emoji:back")}
              hide={() => lastEvent.set("emoji:hide")}
              show={() => lastEvent.set("emoji:show")}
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
}

mount(() => <FeatureViewsHarness />);
