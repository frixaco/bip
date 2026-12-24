import { List, cleanup, computed, effect, resource, signal, Text, View } from "nsh";
import { Button } from "nsh/base";
import { Extensions, ExtensionSurface, type ExtensionCommand, type ExtensionInfo, type ResultRow } from "bip-native";
import { commands } from "../../state/commands";
import { guests, message, profile } from "../../state/profile";
import { Control } from "../../ui/Controls";

// One timer per manifest entry, independent of the number of visible widgets.
export function backgroundTasks() {
  const jobs = computed(() => guests().flatMap(g => g.background.map((seconds, i) => ({
    route: `background:${g.name}/${i}`, seconds,
  }))), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  effect(() => {
    const stop = jobs().map(({route, seconds}) => {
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
        for (const hit of hits) rows.push({ id: `${route}/${hit.id}`, label: hit.title,
          kind: g.title, group: "Extensions", target: hit.value, actions: ["insert"] });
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
  return [count && `${count} command${count === 1 ? "" : "s"}`, row.launcher.length && "Launcher widget",
    row.island.length && "Island widget", row.search && "Search provider", row.background.length && "Background task"]
    .filter(Boolean).join(" · ");
}

function diagnostic(error: unknown) {
  return String(error).replace(/^(Error: )+/, "");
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
  return <Control id={`reload-${p.name}`} label={requested() === p.name ? "Reload requested" : "Reload"}
    subject={p.name} press={reload} disabled={p.disabled || requested() === p.name} />;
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
  const busy = () => pending() || catalog.loading() || !!running();
  const error = () => failure() || (catalog.error() ? `Couldn’t read extensions: ${diagnostic(catalog.error())}` : "");
  const blocked = () => busy() || !!error();
  let disposed = false;
  cleanup(() => { disposed = true; });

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

  return (
    <View class="flex-1">
      <View class="flex-row items-center px-4 py-2 border-b border-border">
        <Text class="flex-1 text-sm text-muted-foreground" accessibilityLiveRegion="polite">
          {running() ? "Running action…" : busy() ? "Reading extensions…" : "Changes last until Bip quits"}
        </Text>
        <Control id="extensions-refresh" label="Refresh" subject="extensions" disabled={busy()} press={() => refresh()} />
      </View>
      <If when={error()}>
        <Text role="alert" class="px-4 py-2 text-sm text-destructive select-text">{error()}</Text>
      </If>
      <List testID="extensions" accessibilityLabel="Extensions" each={catalog() ?? []} keyExtractor={row => row.name}
        estimatedItemSize={84} class="flex-1" contentClass="pb-3"
        empty={<If when={!error() && !busy()}>
          <Text class="pt-20 text-center text-sm text-muted-foreground">
            {profile() ? "No extensions found. Add an extension and refresh the list." : "Waiting for Bip to load your profile…"}
          </Text>
        </If>}>
        {row => {
          const details = computed(() => contributions(row()));
          return <View class="px-3 py-2 gap-1 border-b border-border">
            <View class="flex-row items-center gap-2">
              <View class="flex-1 min-w-0 gap-0.5">
                <Text role="header" class="line-clamp-1 text-[13px] text-foreground">{row().title}</Text>
                <Text class="text-[11px] text-muted-foreground">
                  {details()
                    ? !row().approved
                      ? `Needs approval · ${details()}`
                      : `${row().enabled ? "Enabled" : "Disabled"} · ${details()}`
                    : "Unavailable · Fix the issue below, then refresh"}
                </Text>
              </View>
              <If when={details()}>
                <If when={!row().approved} else={<>
                  <If when={row().permissions.length}>
                    <Control id={`revoke-${row().name}`} label="Revoke" subject={row().title}
                      disabled={blocked()} press={() => changeAccess(row(), false)} />
                  </If>
                  <If when={row().enabled}><Reload name={row().name} disabled={blocked()} /></If>
                  <Control id={`toggle-${row().name}`} label={row().enabled ? "Disable" : "Enable"} subject={row().title}
                    disabled={blocked()} press={() => refresh(row())} />
                </>}>
                  <Control id={`approve-${row().name}`} label="Approve" subject={row().title}
                    disabled={blocked()} press={() => changeAccess(row(), true)} />
                </If>
              </If>
            </View>
            <If when={row().permissions.length}>
              <Text class="text-[11px] text-muted-foreground">
                {`${row().approved ? "Granted" : "Requests"}: ${row().permissions.join(" · ")}`}
              </Text>
            </If>
            <If when={row().error}>
              <Text class="text-xs text-destructive select-text">{details() ? `Last error: ${diagnostic(row().error)}` : row().error}</Text>
            </If>
            <If when={row().enabled}>
              <Each of={row().commands} key={command => command.id}>
                {command => {
                  const verb = () => commands[command().action ? "extension" : "view"].label;
                  return <Button testID={command().id} accessibilityLabel={`${verb()}: ${command().title} (${row().name})`}
                    disabled={blocked()} onPress={() => open(command())}
                    class="flex-row items-center gap-2 px-2 py-1 border border-border focus-visible:bg-accent disabled:opacity-50">
                    <Text class="flex-1 line-clamp-1 text-xs text-foreground">{command().title}</Text>
                    <Text class="text-[11px] text-muted-foreground">{running() === command().id ? "Running…" : verb()}</Text>
                  </Button>;
                }}
              </Each>
            </If>
          </View>;
        }}
      </List>
    </View>
  );
}

export function ExtensionView(p: { command: string }) {
  const name = () => p.command.slice(4).split("/")[0];
  return (
    <View class="flex-1">
      <ExtensionSurface command={p.command} class="flex-1" />
      <View class="flex-row items-center gap-3 px-4 py-2 border-t border-border">
        <Text class="flex-1 line-clamp-1 text-sm text-muted-foreground">Extension: {name()}</Text>
        <Text class="text-xs text-muted-foreground">Esc to go back</Text>
        <Reload name={name()} />
      </View>
    </View>
  );
}
