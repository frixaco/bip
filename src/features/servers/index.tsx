import { List, Text, View, cleanup, computed, effect, keymap, resource, signal, type InputRef, type ListRef } from "nsh";
import { Button, Input } from "nsh/base";
import { Bip } from "bip-native";
import {
  ActionPanel,
  ClearSearch,
  Control,
  DialogBox,
  HelpButton,
  Icon,
  IconButton,
  LENSES,
  LensStrip,
  Toast,
  type LensId,
  type ShortcutHint,
} from "../../ui";
import { focusOnPaletteOpen } from "../../ui/paletteFocus";
import { searchBar, searchText } from "../../ui/tokens";

export type ServerRow = {
  id: string;
  name: string;
  pid: number;
  port: number | null;
  url: string | null;
};

export function ServerStopButton(p: { row: ServerRow; press: () => void; island?: boolean }) {
  return (
    <IconButton
      id={p.island ? `stop-${p.row.id}` : `palette-server-stop-${p.row.id}`}
      icon="circle-stop"
      size={17}
      tone={p.island ? "on-blackout" : "secondary"}
      tooltipPlacement="left"
      label={`Stop ${p.row.name} (${p.row.port ?? `PID ${p.row.pid}`})`}
      press={p.press}
      class={p.island
        ? "size-6 shrink-0 rounded-[6px] opacity-75 hover:opacity-100 hover:bg-destructive/20 focus-visible:bg-on-blackout/15 active:opacity-75"
        : "hover:bg-destructive/15"}
    />
  );
}

const SERVERS_SHORTCUTS: readonly ShortcutHint[] = [
  { label: "Open in browser", keys: "↵" },
  { label: "Copy address", keys: "⌘↵" },
  { label: "Actions menu", keys: "⌘K" },
  { label: "Switch lens", keys: "Tab" },
  { label: "Clear / Back", keys: "Esc" },
];

export function ServersView(p: { selectLens: (lens: LensId) => void; back: () => void; hide: () => void; show: () => void }) {
  let disposed = false;
  cleanup(() => { disposed = true; });
  const filter = signal("");
  const selectedId = signal<string | null>(null);
  const panel = signal(false);
  const helpOpen = signal(false);
  const confirmForce = signal<ServerRow | null>(null);
  let field: InputRef | undefined;
  let serverList: ListRef | undefined;
  let first = 0, last = 0;
  focusOnPaletteOpen(() => panel() || confirmForce() ? undefined : field);
  const error = signal("");
  const servers = resource(() => Bip.request({ method: "servers.list" }) as Promise<ServerRow[]>);
  const rows = computed(() => {
    const q = filter().trim().toLowerCase();
    const list = servers() ?? [];
    if (!q) return list;
    return list.filter(item =>
      item.name.toLowerCase().includes(q)
      || (item.url?.toLowerCase().includes(q) ?? false)
      || String(item.port ?? item.pid).includes(q));
  });
  const selected = computed(() => rows().find(item => item.id === selectedId()) ?? rows()[0]);

  function refreshServers() {
    error.set("");
    servers.refetch();
  }

  function moveSelection(step: 1 | -1) {
    const list = rows();
    if (!list.length) return;
    const current = selected();
    const index = current ? list.findIndex(item => item.id === current.id) : 0;
    const next = (index + step + list.length) % list.length;
    selectedId.set(list[next].id);
    if (next < first || next > last) {
      serverList?.scrollToIndex({ index: next, viewPosition: next < first ? 0 : 1, animated: false });
    }
  }

  async function executeStop(row: ServerRow, force: boolean) {
    error.set("");
    try {
      await Bip.request({ method: "servers.stop", id: row.id, force });
      servers.refetch();
    } catch (e) {
      error.set(String(e));
    }
  }

  async function runServerAction(action: string, row = selected()) {
    if (!row) return;
    panel.set(false);
    helpOpen.set(false);
    if (action === "force-quit") {
      confirmForce.set(row);
      return;
    }
    if (action === "stop") return executeStop(row, false);
    if (!row.url) return;
    error.set("");
    p.hide();
    try {
      if (action === "open") {
        await Bip.request({ method: "servers.open", id: row.id });
      } else if (action === "copy") {
        await Bip.write(row.url, false);
      }
      if (!disposed) filter.set("");
    } catch (e) {
      if (disposed) return;
      p.show();
      error.set(String(e));
    }
  }

  const menuItems = computed(() => {
    const row = selected();
    if (!row) return [];
    const items = [];
    if (row.url) {
      items.push({ id: "open", label: "Open in Browser" });
      items.push({ id: "copy", label: "Copy Address" });
    }
    items.push({ id: "stop", label: "Stop Server" });
    items.push({ id: "force-quit", label: "Force Stop Server" });
    return items;
  });

  function cycleLens(step: 1 | -1) {
    const idx = LENSES.findIndex(item => item.id === "servers");
    const next = LENSES[(idx + step + LENSES.length) % LENSES.length];
    p.selectLens(next.id);
  }

  effect(() => {
    if (confirmForce()) return;
    keymap.bind("mod+k", () => {
      helpOpen.set(false);
      if (panel()) panel.set(false);
      else if (menuItems().length) panel.set(true);
    }, { when: "always" });
    if (panel()) return;
    keymap.bind("escape", () => {
      if (helpOpen()) helpOpen.set(false);
      else if (filter()) filter.set("");
      else p.back();
    }, { when: "always" });
    keymap.bind("tab", () => cycleLens(1), { when: "always", overFocused: true });
    keymap.bind("shift+tab", () => cycleLens(-1), { when: "always", overFocused: true });
    keymap.bind("down", () => moveSelection(1), { when: "always", overFocused: true, repeat: true });
    keymap.bind("up", () => moveSelection(-1), { when: "always", overFocused: true, repeat: true });
    keymap.bind("enter", () => {
      const row = selected();
      if (row?.url) void runServerAction("open", row);
    }, { when: "always", overFocused: true });
    keymap.bind("mod+enter", () => {
      const row = selected();
      if (row?.url) void runServerAction("copy", row);
    }, { when: "always", overFocused: true });
  });

  const displayAddress = (row: ServerRow) => row.url ? row.url.replace(/^https?:\/\//, "") : row.name;

  return (
    <View testID="servers-view" role="region" accessibilityLabel="Dev servers" class="flex-1">
      <View testID="servers-bar" class={searchBar} desktop={{ windowDrag: true }}>
        <Icon testID="servers-search-icon" accessibilityLabel="Dev servers icon" name="server" size={16} tone="muted" />
        <Input
          testID="servers-search"
          accessibilityLabel="Filter dev servers"
          placeholder="Filter dev servers…"
          ref={ref => { field = ref; }}
          autoFocus
          value={filter()}
          onChange={e => filter.set(e.value)}
          onSubmit={() => {
            const row = selected();
            if (row?.url) void runServerAction("open", row);
          }}
          desktop={{ windowDrag: false }}
          class={searchText}
        />
        <If when={filter()}>
          <View desktop={{ windowDrag: false }}>
            <ClearSearch clear={() => filter.set("")} />
          </View>
        </If>
        <View desktop={{ windowDrag: false }}>
          <IconButton id="servers-refresh" icon="refresh" label="Refresh servers" press={refreshServers} />
        </View>
      </View>
      <View desktop={{ windowDrag: true }}>
        <LensStrip active="servers" select={p.selectLens} />
      </View>
      <If when={!rows().length}>
        <View class="flex-1 items-center justify-center gap-2.5">
          <Text class="text-[14px] text-muted-foreground">
            {servers.loading() ? "Checking dev servers…" : servers.error() ? "Couldn’t check dev servers"
              : filter() ? "No matching dev servers" : "No dev servers running"}
          </Text>
          <If when={!!servers.error() && !servers.loading()}>
            <Control id="servers-retry" label="Try Again" press={refreshServers} />
          </If>
        </View>
      </If>
      <List
        ref={ref => { serverList = ref; }}
        testID="servers-list"
        accessibilityLabel="Running dev servers"
        class={rows().length ? "flex-1 mt-2 mb-14" : "hidden"}
        contentClass="px-2 gap-1.5"
        each={rows()}
        keyExtractor={item => item.id}
        estimatedItemSize={40}
        viewabilityConfig={{ itemVisibleThreshold: 1 }}
        onViewableItemsChange={({ viewableItems }) => {
          first = viewableItems[0]?.index ?? 0;
          last = viewableItems.at(-1)?.index ?? 0;
        }}
      >
        {item => {
          const active = () => selected()?.id === item().id;
          return (
            <View
              testID={`palette-server-${item().id}`}
              role="region"
              accessibilityLabel={`${item().name} server`}
              accessibilityState={{ selected: active() }}
              class={`h-10 flex-row items-center gap-2.5 px-2.5 rounded-[9px] ${active() ? "bg-accent" : "hover:bg-secondary"}`}
            >
              <Button
                testID={`palette-server-open-${item().id}`}
                accessibilityLabel={`${item().name}, ${item().url ?? `PID ${item().pid}`}`}
                onPress={() => {
                  selectedId.set(item().id);
                  if (item().url) void runServerAction("open", item());
                }}
                class="flex-1 flex-row items-center gap-2.5 h-full"
              >
                <Icon name="server" size={15} tone="secondary" />
                <Text class="max-w-[60%] text-[14px] text-foreground tabular-nums line-clamp-1">{displayAddress(item())}</Text>
                <Text class="flex-1 text-[12px] text-muted-foreground line-clamp-1">
                  {item().url ? item().name : `PID ${item().pid}`}
                </Text>
              </Button>
              <If when={item().url}>
                <IconButton
                  id={`palette-server-copy-${item().id}`}
                  icon="copy"
                  tooltipPlacement="left"
                  label={`Copy address for ${displayAddress(item())}`}
                  press={() => void runServerAction("copy", item())}
                />
              </If>
              <ServerStopButton row={item()} press={() => void runServerAction("stop", item())} />
            </View>
          );
        }}
      </List>
      <If when={String(error() || servers.error() || "")}>
        {text => (
          <View class="absolute left-3 right-12 bottom-3">
            <Toast id="servers-toast" message={text()} icon="alert" tone="destructive" />
          </View>
        )}
      </If>
      <If when={!panel() && !confirmForce()}>
        <View class="absolute right-3 bottom-3">
          <HelpButton shortcuts={SERVERS_SHORTCUTS} open={helpOpen()} onOpenChange={helpOpen.set} />
        </View>
      </If>
      <If when={panel()}>
        <ActionPanel items={menuItems()} close={() => panel.set(false)} run={id => void runServerAction(id)} />
      </If>
      <If when={confirmForce()}>
        {target => (
          <DialogBox
            id="servers-force-dialog"
            open
            destructive
            title={`Force stop ${target().name}?`}
            description="This terminates the process immediately without letting it clean up."
            onClose={() => confirmForce.set(null)}
            actions={
              <>
                <Control id="servers-force-cancel" label="Cancel" press={() => confirmForce.set(null)} />
                <Control
                  id="servers-force-confirm"
                  label="Force Stop"
                  selected
                  press={() => {
                    const row = target();
                    confirmForce.set(null);
                    void executeStop(row, true);
                  }}
                />
              </>
            }
          />
        )}
      </If>
    </View>
  );
}
