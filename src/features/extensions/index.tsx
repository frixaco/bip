import { List, Scroll, cleanup, computed, effect, resource, signal, Text, View } from "nsh";
import { Button } from "nsh/base";
import { Extensions, ExtensionSurface, type ExtensionCommand, type ExtensionInfo, type ResultRow } from "bip-native";
import { commands } from "../../state/commands";
import { guests, message, profile } from "../../state/profile";
import { Chip, Control, DialogBox, Icon, IconButton, Toggle, type IconName } from "../../ui";
import { cardSurface } from "../../ui/tokens";

// One timer per manifest entry, independent of the number of visible widgets.
export function backgroundTasks() {
  const jobs = computed(() => guests().flatMap(g => g.background.map((seconds, i) => ({
    route: `background:${g.name}/${i}`, seconds,
  }))), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  effect(() => {
    const stop = jobs().map(({ route, seconds }) => {
      let busy = false;
      const timer = setInterval(async () => {
        if (busy) return;
        busy = true;
        try { await Extensions.invoke(route, ""); }
        catch (e) { console.warn(route, String(e)); }
        finally { busy = false; }
      }, seconds * 1000);
      return () => { clearInterval(timer); void Extensions.stop(route); };
    });
    return () => stop.forEach(cancel => cancel());
  });
}

type Hit = { id: string; title: string; value: string };

export function providerResults(query: () => string) {
  const text = computed(query);
  const active = computed(() => !!text());
  const providers = computed(() => active() ? guests().filter(g => g.search) : []);
  const key = computed(() => text() && providers().length ? { text: text(), providers: providers() } : null);
  const data = signal<{ req: ReturnType<typeof key>; hits: ResultRow[] }>();
  effect(() => {
    const open = providers();
    return () => open.forEach(g => { void Extensions.stop(`search:${g.name}/search`); });
  });
  effect(() => {
    const req = key();
    if (!req) return;
    let current = true;
    const rows: ResultRow[] = [];
    req.providers.forEach(async g => {
      const route = `search:${g.name}/search`;
      try {
        const hits = await Extensions.invoke(route, req.text) as Hit[];
        if (!current || !hits.length) return;
        for (const hit of hits) {
          rows.push({
            id: `${route}/${hit.id}`,
            label: hit.title,
            kind: g.title,
            group: "Extensions",
            target: hit.value,
            actions: ["insert"],
          });
        }
        data.set({ req, hits: [...rows] });
      } catch (e) {
        if (current) console.warn(route, String(e));
      }
    });
    return () => { current = false; };
  });
  return computed(() => {
    const result = data();
    return result && result.req === key() ? result.hits : [];
  });
}

function contributions(row: ExtensionInfo) {
  const count = row.commands.length;
  return [
    count && `${count} command${count === 1 ? "" : "s"}`,
    row.launcher.length && "Launcher widget",
    row.island.length && "Island widget",
    row.search && "Search provider",
    row.background.length && "Background task",
  ].filter(Boolean).join(" · ");
}

function telemetrySummary(row: ExtensionInfo) {
  const calls = row.calls ?? 0;
  const heapLimitMb = row.heapLimitMb ?? 256;
  const activeViews = row.activeViews ?? 0;
  const parts = [
    `${calls} ${calls === 1 ? "call" : "calls"}`,
    `${heapLimitMb} MB limit`,
  ];
  if (activeViews > 0) {
    parts.push(`${activeViews} ${activeViews === 1 ? "view" : "views"}`);
  }
  return parts.join(" · ");
}

function diagnostic(error: unknown) {
  return String(error).replace(/^(Error: )+/, "");
}

function capabilityIcon(permission: string): IconName {
  const lower = permission.toLowerCase();
  if (lower.startsWith("exec")) return "terminal";
  if (lower.startsWith("net")) return "globe";
  if (lower.startsWith("secret")) return "lock";
  if (lower.startsWith("clipboard")) return "clipboard";
  if (lower.startsWith("inherit")) return "alert";
  return "sliders";
}

// The host accepts a reload request synchronously. Only the surface can report a build failure.
function Reload(p: { name: string; disabled?: boolean }) {
  const requested = signal("");
  let timer: ReturnType<typeof setTimeout>;
  cleanup(() => clearTimeout(timer));
  function reload() {
    Extensions.reload(p.name);
    requested.set(p.name);
    clearTimeout(timer);
    timer = setTimeout(() => requested.set(""), 1500);
  }
  return (
    <Control
      id={`reload-${p.name}`}
      label={requested() === p.name ? "Reloading…" : "Reload"}
      subject={p.name}
      press={reload}
      disabled={p.disabled || requested() === p.name}
    />
  );
}

/** The palette owns navigation; discovery never starts an extension. */
export function ManageExtensions(p: {
  onOpen: (command: string) => void | Promise<void>;
  onChange?: () => void | Promise<void>;
}) {
  const catalog = resource(profile, () => Extensions.list());
  const pending = signal(false);
  const running = signal("");
  const failure = signal("");
  const expandedLogs = signal<Record<string, boolean>>({});
  const removing = signal<ExtensionInfo>();
  const busy = () => pending() || catalog.loading() || !!running();
  const error = () => failure() || (catalog.error() ? `Couldn’t read extensions: ${diagnostic(catalog.error())}` : "");
  const blocked = () => busy() || !!error();
  let disposed = false;
  cleanup(() => { disposed = true; });

  function toggleLogs(name: string) {
    expandedLogs.update(prev => ({ ...prev, [name]: !prev[name] }));
  }

  async function open(command: ExtensionCommand) {
    if (blocked()) return;
    if (command.action) running.set(command.id);
    try {
      await p.onOpen(command.id);
    } catch (e) {
      if (!disposed) failure.set(`Command unavailable: ${diagnostic(e)}`);
    } finally {
      // The palette stays here on action failure. Read the host's last error.
      if (command.action && !disposed) {
        running.set("");
        catalog.refetch();
      }
    }
  }

  async function refresh(row?: ExtensionInfo) {
    if (busy()) return;
    const previous = profile();
    pending.set(true);
    failure.set("");
    try {
      if (row) Extensions.setEnabled(row.name, !row.enabled);
      // The palette updates the catalog and publishes a new profile. Wait for it
      // before offering commands, especially ones that have just been enabled.
      await p.onChange?.();
      if (!disposed && previous === profile()) {
        if (p.onChange && message()) failure.set(`Couldn’t refresh extensions: ${diagnostic(message())}`);
        catalog.refetch();
      }
    } catch (e) {
      if (!disposed) failure.set(`Couldn’t refresh extensions: ${diagnostic(e)}`);
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function changeAccess(row: ExtensionInfo, allow: boolean) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (allow) await Extensions.approve(row.name);
      else await Extensions.revoke(row.name);
      await p.onChange?.();
      if (!disposed) catalog.refetch();
    } catch (e) {
      if (!disposed) failure.set(`Couldn’t update permissions: ${diagnostic(e)}`);
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function confirmRemove() {
    const target = removing();
    if (!target || busy()) return;
    pending.set(true);
    failure.set("");
    try {
      await Extensions.remove(target.name);
      removing.set(undefined);
      expandedLogs.update(prev => {
        if (!(target.name in prev)) return prev;
        const next = { ...prev };
        delete next[target.name];
        return next;
      });
      await p.onChange?.();
      if (!disposed) catalog.refetch();
    } catch (e) {
      if (!disposed) {
        removing.set(undefined);
        failure.set(`Couldn’t remove extension: ${diagnostic(e)}`);
      }
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  return (
    <View class="flex-1" testID="manage-extensions">
      <View class="flex-row items-center px-4 py-2.5 gap-2 border-b border-divider" desktop={{ windowDrag: true }}>
        <Text class="flex-1 text-[12px] text-muted-foreground" accessibilityLiveRegion="polite">
          {running() ? "Running action…" : busy() ? "Reading extensions…" : "Changes apply immediately"}
        </Text>
        <View desktop={{ windowDrag: false }}>
          <Control id="extensions-refresh" label="Refresh" subject="extensions" disabled={busy()} press={() => void refresh()} />
        </View>
      </View>

      <If when={error()}>
        <View class="mx-4 mt-3 px-3 py-2 rounded-[10px] bg-secondary border border-destructive flex-row items-center gap-2">
          <Icon name="alert" size={14} tone="destructive" />
          <Text role="alert" class="flex-1 text-[12px] text-destructive select-text">{error()}</Text>
        </View>
      </If>

      <List
        testID="extensions"
        accessibilityLabel="Extensions"
        each={catalog() ?? []}
        keyExtractor={row => row.name}
        estimatedItemSize={124}
        class="flex-1"
        contentClass="p-4 gap-3"
        empty={
          <If when={!error() && !busy()}>
            <View class="pt-16 items-center gap-2">
              <Icon name="puzzle" size={22} tone="muted" />
              <Text class="text-center text-[13px] text-muted-foreground">
                {profile() ? "No extensions found. Add an extension and refresh." : "Waiting for Bip to load your profile…"}
              </Text>
            </View>
          </If>
        }
      >
        {row => {
          const details = computed(() => contributions(row()));
          const logs = computed(() => row().logs ?? []);
          const logsOpen = computed(() => !!expandedLogs()[row().name]);
          const engineRunning = computed(() => Boolean(row().running));
          const statusChip = computed(() => {
            if (!details()) return { label: "Unavailable", icon: "alert" as IconName, tone: "destructive" as const };
            if (!row().approved) return { label: "Needs Approval", icon: "lock" as IconName, tone: "primary" as const };
            if (row().enabled) return { label: "Enabled", icon: "check" as IconName, tone: "primary" as const };
            return { label: "Disabled", icon: undefined, tone: "muted" as const };
          });

          return (
            <View testID={`extension-card-${row().name}`} class={`${cardSurface} p-3.5 gap-2.5`}>
              <View class="flex-row items-center gap-3">
                <View class="size-8 rounded-[9px] bg-secondary border border-divider items-center justify-center">
                  <Icon
                    name="puzzle"
                    size={15}
                    tone={!details() ? "destructive" : row().enabled && row().approved ? "primary" : "muted"}
                  />
                </View>

                <View class="flex-1 min-w-0 gap-1">
                  <View class="flex-row items-center gap-2">
                    <Text role="header" class="line-clamp-1 text-[14px] font-medium text-foreground">
                      {row().title}
                    </Text>
                    <Chip
                      id={`status-${row().name}`}
                      label={statusChip().label}
                      icon={statusChip().icon}
                      tone={statusChip().tone}
                    />
                  </View>
                  <Text class="text-[11px] text-muted-foreground line-clamp-1">
                    {details() || "Fix the manifest error below, then refresh"}
                  </Text>
                </View>

                <View class="flex-row items-center gap-2">
                  <If when={details()}>
                    <If
                      when={!row().approved}
                      else={
                        <>
                          <If when={row().permissions.length}>
                            <Control
                              id={`revoke-${row().name}`}
                              label="Revoke"
                              subject={row().title}
                              disabled={blocked()}
                              press={() => void changeAccess(row(), false)}
                            />
                          </If>
                          <If when={row().enabled}>
                            <Reload name={row().name} disabled={blocked()} />
                          </If>
                          <Toggle
                            id={`toggle-${row().name}`}
                            label={`${row().enabled ? "Disable" : "Enable"} ${row().title}`}
                            checked={row().enabled}
                            disabled={blocked()}
                            set={() => void refresh(row())}
                          />
                        </>
                      }
                    >
                      <Chip
                        id={`approve-${row().name}`}
                        label="Approve"
                        icon="check"
                        tone="primary"
                        accessibilityLabel={`Approve ${row().title}`}
                        disabled={blocked()}
                        press={() => void changeAccess(row(), true)}
                      />
                    </If>
                  </If>

                  <If when={row().name}>
                    <IconButton
                      id={`remove-${row().name}`}
                      icon="trash"
                      size={14}
                      tone="destructive"
                      label={`Remove ${row().title}`}
                      disabled={blocked()}
                      press={() => removing.set(row())}
                    />
                  </If>
                </View>
              </View>

              <If when={row().name}>
                <View class="flex-row items-center justify-between gap-2 pt-1.5 border-t border-divider">
                  <View class="flex-row items-center gap-2 flex-1 min-w-0">
                    <Chip
                      id={`runtime-${row().name}`}
                      label={engineRunning() ? "Running" : "Idle"}
                      icon={engineRunning() ? "play" : "stop"}
                      tone={engineRunning() ? "primary" : "muted"}
                    />
                    <Text testID={`metrics-${row().name}`} class="text-[11px] text-muted-foreground line-clamp-1">
                      {telemetrySummary(row())}
                    </Text>
                  </View>

                  <Button
                    testID={`logs-toggle-${row().name}`}
                    accessibilityLabel={`${logsOpen() ? "Hide" : "Show"} logs for ${row().title}`}
                    expanded={logsOpen()}
                    onPress={() => toggleLogs(row().name)}
                    class="h-6 px-2 rounded-[7px] bg-secondary border border-divider hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1"
                  >
                    <Icon name={logsOpen() ? "chevron-down" : "chevron-right"} size={11} tone="muted" />
                    <Text class="text-[11px] text-secondary-foreground">
                      {logs().length > 0 ? `Logs (${logs().length})` : "Logs"}
                    </Text>
                  </Button>
                </View>
              </If>

              <If when={logsOpen()}>
                <View
                  testID={`logs-drawer-${row().name}`}
                  class="px-2.5 py-2 rounded-[8px] bg-secondary border border-divider"
                >
                  <If
                    when={logs().length > 0}
                    else={<Text class="text-[11px] text-muted-foreground">No runtime logs yet</Text>}
                  >
                    <Scroll class="max-h-36" contentClass="gap-1">
                      <Each of={logs()}>
                        {(line, idx) => (
                          <Text
                            testID={`log-line-${row().name}-${idx()}`}
                            class="text-[11px] text-secondary-foreground select-text"
                          >
                            {line()}
                          </Text>
                        )}
                      </Each>
                    </Scroll>
                  </If>
                </View>
              </If>

              <If when={row().permissions.length}>
                <View testID={`permissions-${row().name}`} class="flex-row flex-wrap items-center gap-1.5">
                  <Each of={row().permissions}>
                    {(perm, idx) => (
                      <Chip
                        id={`cap-${row().name}-${idx()}`}
                        label={perm()}
                        icon={capabilityIcon(perm())}
                        tone={row().approved ? "default" : "primary"}
                      />
                    )}
                  </Each>
                </View>
              </If>

              <If when={row().error}>
                <View
                  testID={`error-${row().name}`}
                  class="px-2.5 py-2 rounded-[8px] bg-secondary border border-destructive flex-row items-start gap-2"
                >
                  <Icon name="alert" size={13} tone="destructive" />
                  <Text class="flex-1 text-[12px] text-destructive select-text">
                    {details() ? `Last error: ${diagnostic(row().error)}` : row().error}
                  </Text>
                </View>
              </If>

              <If when={row().enabled && row().commands.length > 0}>
                <View class="gap-1.5 pt-2 border-t border-divider">
                  <Each of={row().commands} key={command => command.id}>
                    {command => {
                      const verb = () => commands[command().action ? "extension" : "view"].label;
                      return (
                        <Button
                          testID={command().id}
                          accessibilityLabel={`${verb()}: ${command().title} (${row().name})`}
                          disabled={blocked()}
                          onPress={() => void open(command())}
                          class="h-8 px-2.5 rounded-[8px] bg-secondary/60 border border-divider hover:bg-accent focus-visible:bg-accent flex-row items-center gap-2 disabled:opacity-50"
                        >
                          <Icon name={command().action ? "play" : "external-link"} size={13} tone="secondary" />
                          <Text class="flex-1 line-clamp-1 text-[12px] text-foreground">{command().title}</Text>
                          <Text class="text-[11px] text-muted-foreground">
                            {running() === command().id ? "Running…" : verb()}
                          </Text>
                        </Button>
                      );
                    }}
                  </Each>
                </View>
              </If>
            </View>
          );
        }}
      </List>

      <DialogBox
        id="remove-extension-dialog"
        open={!!removing()}
        title={`Remove ${removing()?.title ?? "extension"}?`}
        description={`This permanently deletes "${removing()?.name ?? ""}" from your extensions folder, stops its runtime, and revokes its permissions.`}
        destructive
        onClose={() => { if (!pending()) removing.set(undefined); }}
        actions={
          <>
            <Control
              id="remove-extension-cancel"
              label="Cancel"
              disabled={busy()}
              press={() => removing.set(undefined)}
            />
            <Button
              testID="remove-extension-confirm"
              accessibilityLabel={`Confirm remove ${removing()?.title ?? "extension"}`}
              disabled={busy()}
              onPress={() => void confirmRemove()}
              class="h-7 px-2.5 rounded-[8px] border border-destructive bg-secondary hover:bg-accent focus-visible:bg-accent items-center justify-center disabled:opacity-50"
            >
              <Text class="text-[12px] font-medium text-destructive">Remove</Text>
            </Button>
          </>
        }
      />
    </View>
  );
}

export function ExtensionView(p: { command: string }) {
  const name = () => p.command.slice(4).split("/")[0];
  return (
    <View class="flex-1" testID="extension-view">
      <ExtensionSurface command={p.command} class="flex-1" />
      <View class="absolute right-3 bottom-3">
        <Reload name={name()} />
      </View>
    </View>
  );
}
