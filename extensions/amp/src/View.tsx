import { Button, computed, mount, Scroll, signal, Text, ui, View } from "@bip/api";
import { useAmpThreads } from "./hook";
import { phaseLabel, threadUrl } from "./shared";

function localTime(value: string) {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return value;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}  ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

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
    <View class={`${ui.surface} p-4 gap-3`}>
      <View class="flex-row items-center justify-between gap-2">
        <Text class={`${ui.secondary} flex-1 tabular-nums`} accessibilityLiveRegion="polite">
          {[
            threads().length && `${threads().length} ${threads().length === 1 ? "thread" : "threads"}`,
            waitingCount() && `${waitingCount()} awaiting approval`,
            workingCount() && `${workingCount()} working`,
          ].filter(Boolean).join(" · ")}
        </Text>
        <Button
          testID="amp-refresh"
          accessibilityLabel="Refresh Amp threads"
          disabled={loading()}
          onPress={() => void refresh(true)}
          class={`${ui.button} active:opacity-80`}
        >
          <Text class={ui.title}>{loading() ? "Refreshing…" : "Refresh Threads"}</Text>
        </Button>
      </View>

      <If when={errorNote() && threads().length > 0}>
        <Text role="alert" class={`${ui.error} line-clamp-2 select-text`}>{errorNote()}</Text>
      </If>

      <If
        when={threads().length > 0}
        else={
          <View class="flex-1 items-center justify-center gap-1.5 pb-10">
            <Text class={`${ui.title} font-medium`}>
              {loading() ? "Checking for threads…" : errorNote() ? "Couldn’t load threads" : "No active threads"}
            </Text>
            <If when={!loading()}>
              <Text class={`${errorNote() ? ui.error : ui.secondary} text-center max-w-lg select-text`}>
                {errorNote() ?? "Start a thread in Amp, then refresh to see it here."}
              </Text>
            </If>
          </View>
        }
      >
        <View class="flex-1 flex-row gap-3 min-h-0">
          <Scroll class="flex-1" contentClass="gap-1">
            <Each of={threads()} key={t => t.id}>
              {thread => {
                const needsApproval = () => thread().phase === "awaiting_approval";
                return (
                  <Button
                    testID={`amp-thread-${thread().id}`}
                    accessibilityLabel={`${thread().title}, ${phaseLabel(thread().phase)}`}
                    selected={selectedThread()?.id === thread().id}
                    onPress={() => selectedId.set(thread().id)}
                    class={`${ui.row} min-h-10 border border-transparent hover:bg-secondary selected:bg-accent active:opacity-80 focus-visible:border-ring`}
                  >
                    <Text class={`${ui.title} flex-1 min-w-0 line-clamp-2`}>{thread().title}</Text>
                    <Text class={needsApproval() ? "text-[12px] font-medium text-foreground" : ui.secondary}>
                      {phaseLabel(thread().phase)}
                    </Text>
                  </Button>
                );
              }}
            </Each>
          </Scroll>

          <If when={selectedThread()}>
            {thread => (
              <Scroll testID="amp-inspector" class={`w-[304px] mb-10 ${ui.card}`} contentClass="p-3.5 gap-3">
                <Text role="header" class={`${ui.title} font-medium`}>{thread().title}</Text>
                <Button
                  testID="amp-open-browser"
                  accessibilityLabel={`Open ${thread().title} in browser`}
                  onPress={() => openUrl(threadUrl(thread().id))}
                  class={`${ui.button} active:opacity-80`}
                >
                  <Text class={ui.title}>Open in Browser</Text>
                </Button>
                <View class={ui.divider} />
                <View class="flex-row justify-between items-center">
                  <Text class={ui.secondary}>Status</Text>
                  <Text class={ui.title}>{phaseLabel(thread().phase)}</Text>
                </View>
                <View class="flex-row justify-between items-center">
                  <Text class={ui.secondary}>Source</Text>
                  <Text class={ui.title}>{thread().source === "api" ? "Amp API" : "Local Amp CLI"}</Text>
                </View>
                <If when={thread().updatedAt}>
                  {ts => (
                    <View class="flex-row justify-between items-center">
                      <Text class={ui.secondary}>Updated</Text>
                      <Text class={`${ui.title} tabular-nums`}>{localTime(ts())}</Text>
                    </View>
                  )}
                </If>
                <View class="gap-1">
                  <Text class={ui.secondary}>Thread ID</Text>
                  <Text class="text-[11px] text-foreground font-mono select-text">{thread().id}</Text>
                </View>
              </Scroll>
            )}
          </If>
        </View>
      </If>
    </View>
  );
}

mount(AmpView);
