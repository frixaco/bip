import { Button, computed, mount, Scroll, signal, Text, ui, View } from "@bip/api";
import { useAmpThreads } from "./hook";
import { phaseLabel, threadUrl } from "./shared";

function AmpView() {
  const { threads, waitingCount, workingCount, loading, errorNote, refresh, openUrl } =
    useAmpThreads();
  const selectedId = signal<string | null>(null);

  const selectedThread = computed(() => {
    const id = selectedId();
    const all = threads();
    return (id ? all.find(t => t.id === id) : undefined) ?? all[0] ?? null;
  });

  return (
    <View class={`${ui.surface} p-3 gap-2.5`}>
      <View class="flex-row items-center justify-between gap-2">
        <View class="gap-0.5">
          <Text class={`${ui.title} font-medium`}>Amp Threads</Text>
          <Text class={`${ui.muted} tabular-nums`}>
            {`${waitingCount()} needs approval · ${workingCount()} working · ${threads().length} total`}
          </Text>
        </View>
        <Button
          testID="amp-refresh"
          accessibilityLabel="Refresh Amp threads"
          disabled={loading()}
          onPress={() => void refresh(true)}
          class={ui.button}
        >
          <Text class={ui.title}>{loading() ? "Syncing…" : "Refresh"}</Text>
        </Button>
      </View>

      <If when={errorNote()}>
        {err => <Text class={ui.error}>{err()}</Text>}
      </If>

      <View class="flex-1 flex-row gap-2.5 min-h-0">
        <Scroll class="flex-1" contentClass="gap-1">
          <If
            when={threads().length > 0}
            else={
              <View class={`${ui.card} p-4 items-center justify-center gap-1`}>
                <Text class={ui.secondary}>No active Amp threads</Text>
                <Text class={ui.muted}>
                  Threads from the amp CLI and API approval checks appear here and sync to Dynamic Island.
                </Text>
              </View>
            }
          >
            <Each of={threads()} key={t => t.id}>
              {thread => {
                const isSelected = () => selectedThread()?.id === thread().id;
                const needsApproval = () => thread().phase === "awaiting_approval";
                const isWorking = () => thread().phase === "working";
                return (
                  <Button
                    testID={`amp-thread-${thread().id}`}
                    accessibilityLabel={`${thread().title}, ${phaseLabel(thread().phase)}`}
                    onPress={() => selectedId.set(thread().id)}
                    class={`${ui.row} justify-between ${isSelected() ? "bg-accent" : "hover:bg-secondary"}`}
                  >
                    <View class="flex-1 min-w-0 gap-0.5">
                      <Text class={`${ui.title} line-clamp-1`}>{thread().title}</Text>
                      <Text class={`${ui.muted} tabular-nums line-clamp-1`}>{thread().id}</Text>
                    </View>
                    <View
                      class={`${ui.pill} ${
                        needsApproval() ? "bg-primary-soft border-primary-border" : ""
                      }`}
                    >
                      <Text
                        class={`text-[11px] font-medium ${
                          needsApproval()
                            ? "text-primary"
                            : isWorking()
                              ? "text-foreground"
                              : "text-muted-foreground"
                        }`}
                      >
                        {phaseLabel(thread().phase)}
                      </Text>
                    </View>
                  </Button>
                );
              }}
            </Each>
          </If>
        </Scroll>

        <If when={selectedThread()}>
          {thread => (
            <View testID="amp-inspector" class={`w-[220px] ${ui.card} p-3 gap-2`}>
              <Text class={`${ui.title} font-medium line-clamp-2`}>{thread().title}</Text>
              <View class={ui.divider} />
              <View class="gap-1">
                <Text class={ui.muted}>State</Text>
                <Text
                  class={
                    thread().phase === "awaiting_approval"
                      ? `${ui.accent} font-medium`
                      : ui.secondary
                  }
                >
                  {phaseLabel(thread().phase)}
                </Text>
              </View>
              <View class="gap-1">
                <Text class={ui.muted}>Thread ID</Text>
                <Text class={`${ui.secondary} tabular-nums`}>{thread().id}</Text>
              </View>
              <View class="gap-1">
                <Text class={ui.muted}>Source</Text>
                <Text class={ui.secondary}>
                  {thread().source === "api" ? "Amp API (approval check)" : "Local amp CLI"}
                </Text>
              </View>
              <If when={thread().updatedAt}>
                {ts => (
                  <View class="gap-1">
                    <Text class={ui.muted}>Updated</Text>
                    <Text class={`${ui.secondary} tabular-nums`}>{ts()}</Text>
                  </View>
                )}
              </If>
              <View class="flex-1" />
              <Button
                testID="amp-open-browser"
                accessibilityLabel={`Open ${thread().title} in browser`}
                onPress={() => openUrl(threadUrl(thread().id))}
                class={ui.button}
              >
                <Text class={ui.title}>Open in Browser</Text>
              </Button>
              <Text class={ui.muted}>
                {thread().phase === "idle"
                  ? "Idle threads stay out of Dynamic Island."
                  : "Synced to Dynamic Island via bip.island."}
              </Text>
            </View>
          )}
        </If>
      </View>

      <Text class={ui.muted}>
        Configure your optional Amp API token, host app bundle ID, and agent sounds in Manage Extensions → Settings.
      </Text>
    </View>
  );
}

mount(AmpView);
