import { bip, Button, cleanup, computed, mount, Scroll, Text, ui, View } from "@bip/api";
import { useAmpThreads } from "./hook";
import { phaseLabel, threadUrl } from "./shared";

function AmpWidget() {
  const { threads, waitingCount, workingCount, activeCount, loading, errorNote, refresh, openUrl, pushView } =
    useAmpThreads();
  const topThread = computed(() => threads()[0] ?? null);
  const emptyLabel = () => loading() ? "Checking…" : errorNote() ? "Threads unavailable" : "No active threads";

  const disposers: Array<() => void> = [];

  if (bip.surface.kind === "launcher") {
    void bip.launcher
      .setCardActions([
        { id: "open", label: "Open Amp Threads" },
        { id: "refresh", label: "Refresh Threads" },
      ])
      .catch(() => undefined);

    disposers.push(
      bip.launcher.onCardAction(id => {
        if (id === "open") {
          pushView("show");
        } else if (id === "refresh") {
          void refresh(true);
        }
      }),
    );
    disposers.push(
      bip.onPress(() => {
        pushView("show");
      }),
    );
  }

  cleanup(() => {
    for (const stop of disposers) stop();
  });

  if (bip.surface.kind === "island") {
    return (
      <View testID="amp-island-tile" class="flex-1 h-full p-3.5 gap-2">
        <View class="flex-row items-center justify-between gap-2">
          <Text class={`${ui.islandHeading} text-on-blackout/65`}>Amp Threads</Text>
          <If when={activeCount() > 0}>
            <Text testID="amp-island-count" class="text-[11px] text-on-blackout/65 tabular-nums">
              {`${activeCount()} active`}
            </Text>
          </If>
        </View>

        <If
          when={threads().length > 0}
          else={
            <View class="flex-1 items-center justify-center">
              <Text class="text-[12px] text-on-blackout/65">{emptyLabel()}</Text>
            </View>
          }
        >
          <Scroll class="flex-1" contentClass="gap-1.5">
            <Each of={threads()} key={t => t.id}>
              {thread => {
                const needsApproval = () => thread().phase === "awaiting_approval";
                const isWorking = () => thread().phase === "working";
                return (
                  <Button
                    testID={`island-amp-${thread().id}`}
                    accessibilityLabel={`${thread().title}, ${phaseLabel(thread().phase)}`}
                    onPress={() => openUrl(threadUrl(thread().id))}
                    class="h-8 flex-row items-center justify-between gap-2 rounded-[9px] bg-on-blackout/5 hover:bg-on-blackout/10 focus-visible:bg-on-blackout/15 active:opacity-80 px-2.5"
                  >
                    <Text class="flex-1 text-[12px] text-on-blackout line-clamp-1">
                      {thread().title}
                    </Text>
                    <Text
                      class={`text-[11px] line-clamp-1 ${
                        needsApproval()
                          ? "font-medium text-on-blackout"
                          : isWorking()
                            ? "text-on-blackout/70"
                            : "text-on-blackout/60"
                      }`}
                    >
                      {phaseLabel(thread().phase)}
                    </Text>
                  </Button>
                );
              }}
            </Each>
          </Scroll>
        </If>
      </View>
    );
  }

  const summary = computed(() => {
    const waiting = waitingCount();
    const working = workingCount();
    if (waiting > 0 && working > 0) return `${waiting} to approve · ${working} working`;
    if (waiting > 0) return `${waiting} awaiting approval`;
    if (working > 0) return `${working} working`;
    return threads().length > 0 ? `${threads().length} idle` : emptyLabel();
  });

  return (
    <Button
      testID="amp-launcher-card"
      accessibilityLabel={`Amp Threads. ${summary()}${topThread() ? `. ${topThread()?.title}` : ""}`}
      onPress={() => pushView("show")}
      class="flex-1 h-full px-3 justify-center gap-1 rounded-[10px] hover:bg-secondary/50 focus-visible:bg-accent active:opacity-80"
    >
      <Text class={`${ui.title} font-medium line-clamp-1`}>Amp Threads</Text>
      <Text class={`text-[12px] tabular-nums line-clamp-1 ${waitingCount() ? "text-foreground" : "text-secondary-foreground"}`}>
        {summary()}
      </Text>
      <If when={topThread()}>
        {thread => <Text class={`${ui.muted} line-clamp-1`}>{thread().title}</Text>}
      </If>
    </Button>
  );
}

mount(AmpWidget);
