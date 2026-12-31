import { List, cleanup, computed, effect, signal, Text, View } from "nsh";
import { Button, Input } from "nsh/base";
import { Extensions, ExtensionSurface, type ExtensionCommand, type ResultRow } from "bip-native";
import { commands } from "../../state/commands";
import {
  RELOAD_FEEDBACK_MS,
  clampBackgroundIntervalSeconds,
  extensionDiagnostic,
  extensionSourceLabel,
  useExtensionManager,
} from "../../state/extensions";
import { guests, profile, type GuestExtension } from "../../state/profile";
import { Choices, Control, Icon, IconButton, Toggle } from "../../ui";
import { frosted } from "../../ui/glass";
import {
  ExtensionLogsDrawer,
  ExtensionRemoveDialog,
  ExtensionVerifyBanner,
} from "../../ui/ExtensionParts";
import { cardSurface, inputBase } from "../../ui/tokens";

// One timer per manifest entry, independent of the number of visible widgets.
export function backgroundTasks() {
  const jobs = computed(() => guests().flatMap(g => g.background.map((seconds, i) => ({
    route: `background:${g.name}/${i}`,
    seconds: clampBackgroundIntervalSeconds(seconds),
  }))), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  effect(() => {
    const stop = jobs().map(({ route, seconds }) => {
      let busy = false;
      let active = true;
      const tick = async () => {
        if (busy || !active) return;
        busy = true;
        try { await Extensions.invoke(route, ""); }
        catch (e) { console.warn(route, String(e)); }
        finally { busy = false; }
      };
      const initial = setTimeout(() => { void tick(); }, 200);
      const timer = setInterval(() => { void tick(); }, seconds * 1000);
      return () => {
        active = false;
        clearTimeout(initial);
        clearInterval(timer);
        void Extensions.stop(route);
      };
    });
    return () => stop.forEach(cancel => cancel());
  });
}

type Hit = { id: string; title: string; value: string };

const PROVIDER_DEBOUNCE_MS = 120;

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
    // Per-provider slots guarantee deterministic ordering regardless of resolution timing.
    const slots: ResultRow[][] = req.providers.map(() => []);
    const debounce = setTimeout(() => {
      if (!current) return;
      req.providers.forEach(async (g, index) => {
        const route = `search:${g.name}/search`;
        try {
          const hits = await Extensions.invoke(route, req.text) as Hit[];
          if (!current || !Array.isArray(hits) || !hits.length) return;
          slots[index] = hits.map(hit => ({
            id: `${route}/${hit.id}`,
            label: hit.title,
            kind: g.title,
            group: "Extensions",
            target: hit.value,
            actions: ["insert"],
          }));
          data.set({ req, hits: slots.flat() });
        } catch (e) {
          if (current) console.warn(route, String(e));
        }
      });
    }, PROVIDER_DEBOUNCE_MS);
    return () => {
      current = false;
      clearTimeout(debounce);
    };
  });
  return computed(() => {
    const result = data();
    return result && result.req === key() ? result.hits : [];
  });
}

function contributions(row: GuestExtension) {
  const count = row.commands.length;
  const launcherCount = row.launcher.length
    || (row.widgets?.filter(w => w.surfaces.includes("launcher")).length ?? 0);
  const islandCount = row.island.length
    || (row.widgets?.filter(w => w.surfaces.includes("island")).length ?? 0);
  return [
    count && `${count} command${count === 1 ? "" : "s"}`,
    launcherCount && islandCount
      ? "Launcher & Island widgets"
      : launcherCount ? "Launcher widget" : islandCount && "Island widget",
    row.search && "Search provider",
    row.background.length && "Background task",
  ].filter(Boolean).join(" · ");
}

function telemetrySummary(row: GuestExtension) {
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

/** The palette owns navigation; discovery never starts an extension. */
export function ManageExtensions(p: {
  onOpen: (command: string) => unknown | Promise<unknown>;
  onChange?: () => unknown | Promise<unknown>;
}) {
  const mgr = useExtensionManager({
    onSync: p.onChange,
    prefixedErrors: true,
  });

  const running = signal("");
  const expandedLogs = signal<Record<string, boolean>>({});
  const expandedSettings = signal<Record<string, boolean>>({});
  const installOpen = signal(false);

  const busy = () => mgr.busy() || !!running();
  const blocked = () => busy() || !!mgr.error();
  let disposed = false;
  cleanup(() => { disposed = true; });

  function toggleLogs(name: string) {
    expandedLogs.update(prev => ({ ...prev, [name]: !prev[name] }));
  }

  function toggleSettings(name: string) {
    expandedSettings.update(prev => ({ ...prev, [name]: !prev[name] }));
  }

  async function open(command: ExtensionCommand) {
    if (blocked()) return;
    if (command.action) running.set(command.id);
    try {
      await p.onOpen(command.id);
    } catch (e) {
      if (!disposed) mgr.failure.set(`Command unavailable: ${extensionDiagnostic(e)}`);
    } finally {
      if (command.action && !disposed) {
        running.set("");
        mgr.catalog.refetch();
      }
    }
  }

  return (
    <View class="flex-1" testID="manage-extensions">
      <View class="flex-row items-center px-4 pt-3 gap-2" desktop={{ windowDrag: true }}>
        <Text class="flex-1 text-[12px] text-muted-foreground" accessibilityLiveRegion="polite">
          {running() ? "Running action…" : busy() ? "Updating extensions…"
            : installOpen() ? "Install from a local folder or Git repository" : ""}
        </Text>
        <View class="flex-row items-center gap-2" desktop={{ windowDrag: false }}>
          <Control
            id="extensions-install-toggle"
            label={installOpen() ? "Close Installer" : "Install…"}
            subject={installOpen() ? undefined : "extension"}
            selected={installOpen()}
            disabled={busy()}
            press={() => installOpen.update(v => !v)}
          />
          <Control
            id="extensions-refresh"
            label="Refresh"
            subject="extensions"
            disabled={busy()}
            press={() => void mgr.refreshAll()}
          />
        </View>
      </View>

      <If when={installOpen()}>
        <View testID="extensions-install-panel" class="mx-4 mt-3 gap-2">
          <View class="flex-row items-center gap-2">
            <Input
              testID="extensions-install-input"
              accessibilityLabel="Extension source path or git URL"
              placeholder="Folder path or HTTPS Git URL"
              autoFocus
              value={mgr.installSource()}
              onChange={e => {
                mgr.installSource.set(e.value);
                mgr.sourceVerify.set(undefined);
              }}
              onSubmit={() => void mgr.installExtension(mgr.installSource(), () => installOpen.set(false))}
              class={`flex-1 ${inputBase}`}
            />
            <Control
              id="extensions-verify-source"
              label="Verify"
              subject="extension source"
              disabled={busy() || !mgr.installSource().trim()}
              press={() => void mgr.verifySource()}
            />
            <Control
              id="extensions-install-submit"
              label="Install"
              subject="extension"
              disabled={busy() || !mgr.installSource().trim()}
              press={() => void mgr.installExtension(mgr.installSource(), () => installOpen.set(false))}
            />
          </View>

          <If when={mgr.sourceVerify()}>
            {res => (
              <View
                testID="extensions-verify-result"
                class={`px-2.5 py-2 rounded-[8px] bg-secondary border flex-row items-start gap-2 ${
                  res().ok ? "border-divider" : "border-destructive"
                }`}
              >
                <Icon name={res().ok ? "check" : "alert"} size={13} tone={res().ok ? "foreground" : "destructive"} />
                <View class="flex-1 gap-0.5">
                  <If
                    when={res().ok}
                    else={
                      <Text role="alert" class="text-[12px] text-destructive select-text">
                        {res().error || "Verification failed"}
                      </Text>
                    }
                  >
                    <Text class="text-[12px] font-medium text-foreground">
                      {`${res().title || res().name || "Extension"} · ${res().entries} ${res().entries === 1 ? "entry" : "entries"}`}
                    </Text>
                    <Text class="text-[12px] text-muted-foreground">
                      {res().permissions.length > 0 ? res().permissions.join(" · ") : "No special permissions"}
                    </Text>
                  </If>
                </View>
              </View>
            )}
          </If>
        </View>
      </If>

      <If when={mgr.error()}>
        <View class="mx-4 mt-3 px-3 py-2 rounded-[10px] bg-secondary border border-destructive flex-row items-center gap-2">
          <Icon name="alert" size={14} tone="destructive" />
          <Text role="alert" class="flex-1 text-[12px] text-destructive select-text">{mgr.error()}</Text>
        </View>
      </If>

      <List
        testID="extensions"
        accessibilityLabel="Extensions"
        each={mgr.catalog() ?? []}
        keyExtractor={row => row.name}
        estimatedItemSize={124}
        class="flex-1"
        contentClass="px-4 py-3 gap-3"
        empty={
          <If when={!mgr.error() && !busy()}>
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
          // A failed manifest scan also leaves `installed` false. Only offer valid bundles.
          const available = computed(() => row().bundled && row().installed === false && !row().error);
          const isInstalled = computed(() => !!row().name && (!row().bundled || row().installed !== false));
          const reloading = () => !!mgr.reloading()[row().name];
          const details = computed(() => contributions(row()));
          const logs = computed(() => row().logs ?? []);
          const settingsList = computed(() => row().settings ?? []);
          const logsOpen = computed(() => !!expandedLogs()[row().name]);
          const settingsOpen = computed(() => !!expandedSettings()[row().name]);
          const verifyBanner = computed(() => mgr.verifyResults()[row().name]);
          const provenance = computed(() => [
            row().version,
            row().source && extensionSourceLabel(row().source),
          ].filter(Boolean).join(" · "));

          return (
            <View testID={`extension-card-${row().name}`} role="region" accessibilityLabel={`${row().title} extension`} class={`${cardSurface} p-3.5 gap-2.5`}>
              <View class="flex-row items-center gap-3">
                <View class="flex-1 min-w-0 gap-1">
                  <View class="flex-row items-center gap-2">
                    <Text role="header" class="shrink line-clamp-1 text-[14px] font-medium text-foreground">
                      {row().title}
                    </Text>
                    <If when={provenance()}>
                      {info => <Text class="text-[12px] text-muted-foreground line-clamp-1">{info()}</Text>}
                    </If>
                  </View>
                  <Text class="text-[12px] text-secondary-foreground line-clamp-1">
                    {details() || (available() ? "Available to install" : "Unavailable")}
                  </Text>
                </View>

                <View class="flex-row items-center gap-1.5">
                  <If when={available()}>
                    <Control
                      id={`install-${row().name}`}
                      label="Install"
                      subject={row().title}
                      disabled={busy()}
                      press={() => void mgr.installExtension(`bundled:${row().name}`)}
                    />
                  </If>
                  <If when={isInstalled()}>
                    <Control
                      id={`verify-${row().name}`}
                      label="Verify"
                      subject={row().title}
                      disabled={busy()}
                      press={() => void mgr.verifyExtension(row().name)}
                    />
                    <If when={row().canUpdate}>
                      <Control
                        id={`update-${row().name}`}
                        label="Update"
                        subject={row().title}
                        disabled={busy()}
                        press={() => void mgr.updateExtension(row().name)}
                      />
                    </If>
                    <If when={details() && row().approved}>
                      <If when={row().enabled}>
                        <Control
                          id={`reload-${row().name}`}
                          label={reloading() ? "Reloading…" : "Reload"}
                          subject={row().title}
                          disabled={blocked() || reloading()}
                          press={() => mgr.reloadExtension(row().name)}
                        />
                      </If>
                      <Toggle
                        id={`toggle-${row().name}`}
                        label={`${row().enabled ? "Disable" : "Enable"} ${row().title}`}
                        checked={row().enabled}
                        disabled={blocked()}
                        set={() => void mgr.refreshAll(row())}
                      />
                    </If>

                    <If when={!row().bundled}>
                      <IconButton
                        id={`remove-${row().name}`}
                        icon="trash"
                        size={14}
                        tone="destructive"
                        label={`Remove ${row().title}`}
                        disabled={blocked()}
                        press={() => mgr.removing.set(row())}
                      />
                    </If>
                  </If>
                </View>
              </View>

              <If when={verifyBanner()}>
                {res => (
                  <ExtensionVerifyBanner
                    id={`verify-result-${row().name}`}
                    dismissId={`verify-dismiss-${row().name}`}
                    dismissLabel={`Dismiss verification for ${row().title}`}
                    result={res()}
                    includePermissions
                    onDismiss={() => mgr.dismissVerify(row().name)}
                  />
                )}
              </If>

              <If when={row().permissions.length}>
                <View testID={`permissions-${row().name}`} class="flex-row items-center gap-2">
                  <Icon name="lock" size={13} tone="secondary" />
                  <View class="flex-1 min-w-0 gap-1">
                    <If when={isInstalled() && !row().approved}>
                      <Text class="text-[12px] font-medium text-foreground">Needs Approval</Text>
                    </If>
                    <Text class="text-[12px] text-secondary-foreground">{row().permissions.join(" · ")}</Text>
                  </View>
                  <If when={isInstalled() && details()}>
                    <Control
                      id={`${row().approved ? "revoke" : "approve"}-${row().name}`}
                      label={row().approved ? "Revoke" : "Approve"}
                      subject={row().title}
                      disabled={blocked()}
                      press={() => void mgr.changeAccess(row(), !row().approved)}
                    />
                  </If>
                </View>
              </If>

              <If when={isInstalled()}>
                <View class="flex-row items-center justify-between gap-2 pt-1.5 border-t border-divider">
                  <View class="flex-row items-center gap-2 flex-1 min-w-0">
                    <Text testID={`runtime-${row().name}`} class="text-[12px] font-medium text-secondary-foreground">
                      {row().running ? "Running" : "Idle"}
                    </Text>
                    <Text testID={`metrics-${row().name}`} class="text-[12px] tabular-nums text-muted-foreground line-clamp-1">
                      {telemetrySummary(row())}
                    </Text>
                  </View>

                  <View class="flex-row items-center gap-1.5">
                    <If when={settingsList().length > 0}>
                      <Button
                        testID={`settings-toggle-${row().name}`}
                        accessibilityLabel={`${settingsOpen() ? "Hide" : "Show"} settings for ${row().title}`}
                        expanded={settingsOpen()}
                        onPress={() => toggleSettings(row().name)}
                        class="h-7 px-2 rounded-[8px] hover:bg-secondary focus-visible:bg-accent aria-expanded:bg-accent active:opacity-80 flex-row items-center gap-1.5"
                      >
                        <Icon name="sliders" size={13} tone="secondary" />
                        <Text class="text-[12px] text-foreground">Settings</Text>
                      </Button>
                    </If>

                    <Button
                      testID={`logs-toggle-${row().name}`}
                      accessibilityLabel={`${logsOpen() ? "Hide" : "Show"} logs for ${row().title}`}
                      expanded={logsOpen()}
                      onPress={() => toggleLogs(row().name)}
                      class="h-7 px-2 rounded-[8px] hover:bg-secondary focus-visible:bg-accent aria-expanded:bg-accent active:opacity-80 flex-row items-center gap-1.5"
                    >
                      <Icon name={logsOpen() ? "chevron-down" : "chevron-right"} size={13} tone="secondary" />
                      <Text class="text-[12px] text-foreground">
                        {logs().length > 0 ? `Logs (${logs().length})` : "Logs"}
                      </Text>
                    </Button>
                  </View>
                </View>
              </If>

              <If when={isInstalled() && settingsOpen() && settingsList().length > 0}>
                <View
                  testID={`settings-drawer-${row().name}`}
                  role="region"
                  accessibilityLabel={`${row().title} settings`}
                  class="py-1 gap-3"
                >
                  <Each of={settingsList()} key={s => s.key}>
                    {setting => {
                      const extName = () => row().name;
                      const kind = () => setting().kind;
                      const secret = () => kind() === "secret";
                      const saved = () => secret() && setting().hasSecret;
                      const draft = () => mgr.draftFor(extName(), setting());
                      const save = () => {
                        if (!secret()) return void mgr.saveSetting(extName(), setting().key, draft());
                        const value = draft().trim();
                        if (value) void mgr.saveSecret(extName(), setting().key, value);
                      };
                      const choiceOptions = () =>
                        Object.fromEntries((setting().options ?? []).map(opt => [opt, opt]));
                      return (
                        <View class="flex-row items-center gap-4">
                          <View class="flex-1 min-w-0 gap-0.5">
                            <Text class="text-[12px] font-medium text-foreground">
                              {setting().title}
                            </Text>
                            <If when={setting().description}>
                              {desc => <Text class="text-[11px] text-muted-foreground">{desc()}</Text>}
                            </If>
                            <If when={saved()}>
                              <Text class="text-[11px] text-muted-foreground">Saved in Keychain</Text>
                            </If>
                          </View>

                          <If when={kind() === "bool"}>
                            <Toggle
                              id={`ext-setting-${extName()}-${setting().key}`}
                              label={setting().title}
                              checked={Boolean(setting().value ?? setting().defaultValue)}
                              disabled={busy()}
                              set={val => void mgr.saveSetting(extName(), setting().key, val)}
                            />
                          </If>

                          <If when={kind() === "choice"}>
                            <Choices
                              id={`ext-setting-${extName()}-${setting().key}`}
                              options={choiceOptions()}
                              value={String(setting().value ?? setting().defaultValue ?? setting().options?.[0] ?? "")}
                              set={val => void mgr.saveSetting(extName(), setting().key, val)}
                            />
                          </If>
                          <If when={kind() === "string" || secret()}>
                            <View class="w-[300px] flex-row items-center gap-2">
                              <Input
                                testID={`ext-setting-${extName()}-${setting().key}`}
                                accessibilityLabel={setting().title}
                                masked={secret()}
                                placeholder={saved() ? "Enter a replacement…" : setting().placeholder ?? (secret() ? "Enter secret…" : setting().title)}
                                value={draft()}
                                onChange={e => mgr.setDraft(extName(), setting().key, e.value)}
                                onSubmit={save}
                                class={`flex-1 ${inputBase}`}
                              />
                              <Control
                                id={`ext-setting-save-${extName()}-${setting().key}`}
                                label="Save"
                                subject={setting().title}
                                disabled={busy() || (secret() && !draft().trim())}
                                press={save}
                              />
                              <If when={saved()}>
                                <Control
                                  id={`ext-setting-remove-${extName()}-${setting().key}`}
                                  label="Remove"
                                  subject={setting().title}
                                  disabled={busy()}
                                  press={() => void mgr.saveSecret(extName(), setting().key, null)}
                                />
                              </If>
                            </View>
                          </If>
                        </View>
                      );
                    }}
                  </Each>
                </View>
              </If>

              <If when={isInstalled() && logsOpen()}>
                <ExtensionLogsDrawer
                  id={`logs-drawer-${row().name}`}
                  extName={row().name}
                  logs={logs()}
                  lineTestIdPrefix="log-line"
                />
              </If>

              <If when={row().error}>
                <View
                  testID={`error-${row().name}`}
                  class="px-2.5 py-2 rounded-[8px] bg-secondary border border-destructive flex-row items-start gap-2"
                >
                  <Icon name="alert" size={13} tone="destructive" />
                  <Text class="flex-1 text-[12px] text-destructive select-text">
                    {details() ? `Last error: ${extensionDiagnostic(row().error)}` : row().error}
                  </Text>
                </View>
              </If>

              <If when={isInstalled() && row().enabled && row().commands.length > 0}>
                <View class="gap-1.5">
                  <Each of={row().commands} key={command => command.id}>
                    {command => {
                      const verb = () => commands[command().action ? "extension" : "view"].label;
                      return (
                        <Button
                          testID={command().id}
                          accessibilityLabel={`${verb()}: ${command().title} (${row().name})`}
                          disabled={blocked()}
                          onPress={() => void open(command())}
                          class="h-8 px-2.5 rounded-[8px] bg-secondary hover:bg-accent focus-visible:bg-accent active:opacity-80 flex-row items-center gap-2 disabled:opacity-50"
                        >
                          <Icon name={command().action ? "play" : "external-link"} size={13} tone="secondary" />
                          <Text class="flex-1 line-clamp-1 text-[12px] text-foreground">
                            {running() === command().id ? "Running…" : `${verb()} ${command().title}`}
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

      <ExtensionRemoveDialog
        id="remove-extension-dialog"
        cancelId="remove-extension-cancel"
        confirmId="remove-extension-confirm"
        verb="Remove"
        target={mgr.removing()}
        description={`This stops the extension, revokes its permissions, and permanently deletes the “${mgr.removing()?.name ?? ""}” folder.`}
        busy={busy()}
        pending={mgr.pending()}
        onCancel={() => mgr.removing.set(undefined)}
        onConfirm={() => void mgr.confirmRemove(name => {
          expandedLogs.update(prev => {
            if (!(name in prev)) return prev;
            const next = { ...prev };
            delete next[name];
            return next;
          });
          expandedSettings.update(prev => {
            if (!(name in prev)) return prev;
            const next = { ...prev };
            delete next[name];
            return next;
          });
        })}
      />
    </View>
  );
}

export function ExtensionView(p: { command: string }) {
  const name = () => p.command.slice(4).split("/")[0];
  const reloading = signal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  cleanup(() => { if (timer) clearTimeout(timer); });
  function reload() {
    Extensions.reload(name());
    reloading.set(true);
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => reloading.set(false), RELOAD_FEEDBACK_MS);
  }
  return (
    <View class="flex-1" testID="extension-view">
      <ExtensionSurface command={p.command} class="flex-1" />
      <View class="absolute right-4 bottom-4 rounded-full" style={frosted()}>
        <Button
          testID={`reload-${name()}`}
          accessibilityLabel={`Reload ${name()}`}
          disabled={reloading()}
          class="h-7 flex-row items-center gap-1.5 px-3 rounded-full hover:bg-secondary focus-visible:bg-accent active:opacity-80 disabled:opacity-50"
          onPress={reload}
        >
          <Icon name="refresh" size={12} tone="secondary" />
          <Text class="text-[12px] text-foreground">{reloading() ? "Reloading…" : "Reload Extension"}</Text>
        </Button>
      </View>
    </View>
  );
}
