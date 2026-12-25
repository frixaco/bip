import { List, Scroll, cleanup, computed, effect, resource, signal, Text, View } from "nsh";
import { Button, Input } from "nsh/base";
import { Extensions, ExtensionSurface, type ExtensionCommand, type ResultRow } from "bip-native";
import { commands } from "../../state/commands";
import {
  guests,
  message,
  profile,
  type ExtensionSettingMeta,
  type ExtensionVerifyResult,
  type GuestExtension,
} from "../../state/profile";
import { Chip, Choices, Control, DialogBox, Icon, IconButton, Toggle, type IconName } from "../../ui";
import { cardSurface, inputBase } from "../../ui/tokens";

type ExtensionsHost = typeof Extensions & {
  verify?: (target: string) => Promise<ExtensionVerifyResult>;
  install?: (source: string) => Promise<unknown>;
  update?: (name: string) => Promise<unknown>;
  setSetting?: (name: string, key: string, value: unknown) => Promise<void>;
  setSecret?: (name: string, key: string, value: string | null) => Promise<void>;
};

const host = Extensions as unknown as ExtensionsHost;

// One timer per manifest entry, independent of the number of visible widgets.
export function backgroundTasks() {
  const jobs = computed(() => guests().flatMap(g => g.background.map((seconds, i) => ({
    route: `background:${g.name}/${i}`, seconds,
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

function contributions(row: GuestExtension) {
  const count = row.commands.length;
  const launcherCount = row.launcher.length
    || (row.widgets?.filter(w => w.surfaces.includes("launcher")).length ?? 0);
  const islandCount = row.island.length
    || (row.widgets?.filter(w => w.surfaces.includes("island")).length ?? 0);
  return [
    count && `${count} command${count === 1 ? "" : "s"}`,
    launcherCount && "Launcher widget",
    islandCount && "Island widget",
    row.search && "Search provider",
    row.background.length && "Background task",
  ].filter(Boolean).join(" · ");
}

function sourceLabel(source: string) {
  const lower = source.toLowerCase();
  if (lower === "bundled") return "Built-in";
  if (lower === "git") return "Git";
  if (lower === "local") return "Local";
  return source;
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
  const catalog = resource(profile, async () => (await Extensions.list()) as GuestExtension[]);
  const pending = signal(false);
  const running = signal("");
  const failure = signal("");
  const expandedLogs = signal<Record<string, boolean>>({});
  const expandedSettings = signal<Record<string, boolean>>({});
  const verifyResults = signal<Record<string, ExtensionVerifyResult>>({});
  const settingDrafts = signal<Record<string, string>>({});
  const installOpen = signal(false);
  const installSource = signal("");
  const sourceVerify = signal<ExtensionVerifyResult>();
  const removing = signal<GuestExtension>();
  const busy = () => pending() || catalog.loading() || !!running();
  const error = () => failure() || (catalog.error() ? `Couldn’t read extensions: ${diagnostic(catalog.error())}` : "");
  const blocked = () => busy() || !!error();
  const availableBundled = computed(() => (catalog() ?? []).filter(row => row.installed === false));
  let disposed = false;
  cleanup(() => { disposed = true; });

  function toggleLogs(name: string) {
    expandedLogs.update(prev => ({ ...prev, [name]: !prev[name] }));
  }

  function toggleSettings(name: string) {
    expandedSettings.update(prev => ({ ...prev, [name]: !prev[name] }));
  }

  function draftKey(extName: string, key: string) {
    return `${extName}:${key}`;
  }

  function draftFor(extName: string, setting: ExtensionSettingMeta) {
    const key = draftKey(extName, setting.key);
    const drafts = settingDrafts();
    if (key in drafts) return drafts[key];
    if (setting.kind === "secret") return "";
    return String(setting.value ?? setting.defaultValue ?? "");
  }

  function setDraft(extName: string, key: string, value: string) {
    settingDrafts.update(prev => ({ ...prev, [draftKey(extName, key)]: value }));
  }

  function clearDraft(extName: string, key: string) {
    settingDrafts.update(prev => {
      const k = draftKey(extName, key);
      if (!(k in prev)) return prev;
      const next = { ...prev };
      delete next[k];
      return next;
    });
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

  async function refresh(row?: GuestExtension) {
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

  async function changeAccess(row: GuestExtension, allow: boolean) {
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

  async function verifySource() {
    const source = installSource().trim();
    if (!source || busy()) return;
    pending.set(true);
    failure.set("");
    sourceVerify.set(undefined);
    try {
      if (typeof host.verify !== "function") throw new Error("Verification unavailable");
      const result = await host.verify(source);
      if (!disposed) sourceVerify.set(result);
    } catch (e) {
      if (!disposed) {
        sourceVerify.set({ ok: false, permissions: [], entries: 0, error: diagnostic(e) });
      }
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function installExtension(source: string, clearPanel = false) {
    const trimmed = source.trim();
    if (!trimmed || busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof host.install !== "function") throw new Error("Install unavailable");
      await host.install(trimmed);
      if (!disposed && clearPanel) {
        installSource.set("");
        sourceVerify.set(undefined);
        installOpen.set(false);
      }
      await p.onChange?.();
      if (!disposed) catalog.refetch();
    } catch (e) {
      if (!disposed) failure.set(`Couldn’t install extension: ${diagnostic(e)}`);
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function verifyExtension(name: string) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof host.verify !== "function") throw new Error("Verification unavailable");
      const result = await host.verify(name);
      if (!disposed) verifyResults.update(prev => ({ ...prev, [name]: result }));
    } catch (e) {
      if (!disposed) {
        verifyResults.update(prev => ({
          ...prev,
          [name]: { ok: false, permissions: [], entries: 0, error: diagnostic(e) },
        }));
      }
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function updateExtension(name: string) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof host.update !== "function") throw new Error("Update unavailable");
      await host.update(name);
      await p.onChange?.();
      if (!disposed) catalog.refetch();
    } catch (e) {
      if (!disposed) failure.set(`Couldn’t update extension: ${diagnostic(e)}`);
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function saveSetting(name: string, key: string, value: unknown) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof host.setSetting !== "function") throw new Error("Settings unavailable");
      await host.setSetting(name, key, value);
      clearDraft(name, key);
      await p.onChange?.();
      if (!disposed) catalog.refetch();
    } catch (e) {
      if (!disposed) failure.set(`Couldn’t save setting: ${diagnostic(e)}`);
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function saveSecret(name: string, key: string, value: string | null) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof host.setSecret !== "function") throw new Error("Secrets unavailable");
      await host.setSecret(name, key, value);
      clearDraft(name, key);
      await p.onChange?.();
      if (!disposed) catalog.refetch();
    } catch (e) {
      if (!disposed) failure.set(`Couldn’t update secret: ${diagnostic(e)}`);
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
      expandedSettings.update(prev => {
        if (!(target.name in prev)) return prev;
        const next = { ...prev };
        delete next[target.name];
        return next;
      });
      verifyResults.update(prev => {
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
        <View class="flex-row items-center gap-2" desktop={{ windowDrag: false }}>
          <Control
            id="extensions-install-toggle"
            label="Install…"
            subject="extension"
            selected={installOpen()}
            disabled={busy()}
            press={() => installOpen.update(v => !v)}
          />
          <Control id="extensions-refresh" label="Refresh" subject="extensions" disabled={busy()} press={() => void refresh()} />
        </View>
      </View>

      <If when={installOpen()}>
        <View testID="extensions-install-panel" class="mx-4 mt-3 p-3 rounded-[11px] bg-card border border-divider gap-2.5">
          <View class="flex-row items-center gap-2">
            <Input
              testID="extensions-install-input"
              accessibilityLabel="Extension source path or git URL"
              placeholder="Local folder path or https://… git URL"
              value={installSource()}
              onChange={e => {
                installSource.set(e.value);
                sourceVerify.set(undefined);
              }}
              onSubmit={() => void installExtension(installSource(), true)}
              class={`flex-1 ${inputBase}`}
            />
            <Control
              id="extensions-verify-source"
              label="Verify"
              subject="extension source"
              disabled={busy() || !installSource().trim()}
              press={() => void verifySource()}
            />
            <Control
              id="extensions-install-submit"
              label="Install"
              subject="extension"
              disabled={busy() || !installSource().trim()}
              press={() => void installExtension(installSource(), true)}
            />
          </View>

          <If when={sourceVerify()}>
            {res => (
              <View
                testID="extensions-verify-result"
                class={`px-2.5 py-2 rounded-[8px] bg-secondary border flex-row items-start gap-2 ${
                  res().ok ? "border-primary-border" : "border-destructive"
                }`}
              >
                <Icon name={res().ok ? "check" : "alert"} size={13} tone={res().ok ? "primary" : "destructive"} />
                <View class="flex-1 gap-0.5">
                  <If
                    when={res().ok}
                    else={
                      <Text class="text-[11px] text-destructive select-text">
                        {res().error || "Verification failed"}
                      </Text>
                    }
                  >
                    <Text class="text-[11px] font-medium text-foreground">
                      {`${res().title || res().name || "Extension"} · ${res().entries} ${res().entries === 1 ? "entry" : "entries"}`}
                    </Text>
                    <Text class="text-[11px] text-muted-foreground">
                      {res().permissions.length > 0 ? res().permissions.join(" · ") : "No special permissions"}
                    </Text>
                  </If>
                </View>
              </View>
            )}
          </If>

          <If when={availableBundled().length > 0}>
            <View class="pt-2 border-t border-divider gap-1.5">
              <Text class="text-[11px] font-medium text-muted-foreground">Available Built-in Extensions</Text>
              <View class="flex-row flex-wrap items-center gap-2">
                <Each of={availableBundled()} key={item => item.name}>
                  {item => (
                    <Chip
                      id={`panel-install-${item().name}`}
                      label={`Install ${item().title}`}
                      icon="download"
                      tone="primary"
                      disabled={busy()}
                      press={() => void installExtension(`bundled:${item().name}`)}
                    />
                  )}
                </Each>
              </View>
            </View>
          </If>
        </View>
      </If>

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
          const isInstalled = computed(() => row().installed !== false);
          const details = computed(() => contributions(row()));
          const logs = computed(() => row().logs ?? []);
          const settingsList = computed(() => row().settings ?? []);
          const logsOpen = computed(() => !!expandedLogs()[row().name]);
          const settingsOpen = computed(() => !!expandedSettings()[row().name]);
          const verifyBanner = computed(() => verifyResults()[row().name]);
          const engineRunning = computed(() => Boolean(row().running));
          const statusChip = computed(() => {
            if (!isInstalled()) return { label: "Available", icon: "download" as IconName, tone: "muted" as const };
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
                    tone={!isInstalled() ? "muted" : !details() ? "destructive" : row().enabled && row().approved ? "primary" : "muted"}
                  />
                </View>

                <View class="flex-1 min-w-0 gap-1">
                  <View class="flex-row items-center gap-1.5 flex-wrap">
                    <Text role="header" class="line-clamp-1 text-[14px] font-medium text-foreground">
                      {row().title}
                    </Text>
                    <Chip
                      id={`status-${row().name}`}
                      label={statusChip().label}
                      icon={statusChip().icon}
                      tone={statusChip().tone}
                    />
                    <If when={row().source}>
                      {src => <Chip id={`source-${row().name}`} label={sourceLabel(src())} tone="muted" />}
                    </If>
                  </View>
                  <Text class="text-[11px] text-muted-foreground line-clamp-1">
                    {details() || "Fix the manifest error below, then refresh"}
                  </Text>
                </View>

                <View class="flex-row items-center gap-1.5">
                  <If
                    when={isInstalled()}
                    else={
                      <Chip
                        id={`install-${row().name}`}
                        label="Install"
                        icon="download"
                        tone="primary"
                        accessibilityLabel={`Install ${row().title}`}
                        disabled={busy()}
                        press={() => void installExtension(`bundled:${row().name}`)}
                      />
                    }
                  >
                    <Control
                      id={`verify-${row().name}`}
                      label="Verify"
                      subject={row().title}
                      disabled={busy()}
                      press={() => void verifyExtension(row().name)}
                    />
                    <If when={row().canUpdate}>
                      <Control
                        id={`update-${row().name}`}
                        label="Update"
                        subject={row().title}
                        disabled={busy()}
                        press={() => void updateExtension(row().name)}
                      />
                    </If>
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

                    <If when={row().name && row().bundled !== true}>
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
                  </If>
                </View>
              </View>

              <If when={verifyBanner()}>
                {res => (
                  <View
                    testID={`verify-result-${row().name}`}
                    class={`px-2.5 py-1.5 rounded-[8px] bg-secondary border flex-row items-center gap-2 ${
                      res().ok ? "border-primary-border" : "border-destructive"
                    }`}
                  >
                    <Icon name={res().ok ? "check" : "alert"} size={13} tone={res().ok ? "primary" : "destructive"} />
                    <Text class={`flex-1 text-[11px] select-text ${res().ok ? "text-foreground" : "text-destructive"}`}>
                      {res().ok
                        ? `Verified · ${res().entries} ${res().entries === 1 ? "entry" : "entries"}${
                          res().permissions.length > 0 ? ` · ${res().permissions.length} ${res().permissions.length === 1 ? "permission" : "permissions"}` : ""
                        }`
                        : (res().error || "Verification failed")}
                    </Text>
                    <IconButton
                      id={`verify-dismiss-${row().name}`}
                      icon="x"
                      size={11}
                      tone="muted"
                      label={`Dismiss verification for ${row().title}`}
                      class="size-5"
                      press={() => verifyResults.update(prev => {
                        const next = { ...prev };
                        delete next[row().name];
                        return next;
                      })}
                    />
                  </View>
                )}
              </If>

              <If when={isInstalled() && row().name}>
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

                  <View class="flex-row items-center gap-1.5">
                    <If when={settingsList().length > 0}>
                      <Button
                        testID={`settings-toggle-${row().name}`}
                        accessibilityLabel={`${settingsOpen() ? "Hide" : "Show"} settings for ${row().title}`}
                        expanded={settingsOpen()}
                        onPress={() => toggleSettings(row().name)}
                        class="h-6 px-2 rounded-[7px] bg-secondary border border-divider hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1"
                      >
                        <Icon name="sliders" size={11} tone={settingsOpen() ? "primary" : "muted"} />
                        <Text class="text-[11px] text-secondary-foreground">Settings</Text>
                      </Button>
                    </If>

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
                </View>
              </If>

              <If when={isInstalled() && settingsOpen() && settingsList().length > 0}>
                <View
                  testID={`settings-drawer-${row().name}`}
                  class="px-3 py-2 rounded-[8px] bg-secondary border border-divider gap-2.5"
                >
                  <Each of={settingsList()} key={s => s.key}>
                    {setting => {
                      const extName = () => row().name;
                      const kind = () => setting().kind;
                      const choiceOptions = () =>
                        Object.fromEntries((setting().options ?? []).map(opt => [opt, opt]));
                      return (
                        <View class="gap-1.5">
                          <View class="flex-row items-center justify-between gap-2">
                            <View class="flex-1 min-w-0 gap-0.5">
                              <Text class="text-[12px] font-medium text-foreground line-clamp-1">
                                {setting().title}
                              </Text>
                              <If when={setting().description}>
                                {desc => <Text class="text-[11px] text-muted-foreground">{desc()}</Text>}
                              </If>
                              <If when={kind() === "secret" && setting().hasSecret}>
                                <Text class="text-[11px] text-muted-foreground">Saved in Keychain</Text>
                              </If>
                            </View>

                            <If when={kind() === "bool"}>
                              <Toggle
                                id={`ext-setting-${extName()}-${setting().key}`}
                                label={setting().title}
                                checked={Boolean(setting().value ?? setting().defaultValue)}
                                disabled={busy()}
                                set={val => void saveSetting(extName(), setting().key, val)}
                              />
                            </If>

                            <If when={kind() === "choice"}>
                              <Choices
                                id={`ext-setting-${extName()}-${setting().key}`}
                                options={choiceOptions()}
                                value={String(setting().value ?? setting().defaultValue ?? setting().options?.[0] ?? "")}
                                set={val => void saveSetting(extName(), setting().key, val)}
                              />
                            </If>
                          </View>

                          <If when={kind() === "string"}>
                            <View class="flex-row items-center gap-2">
                              <Input
                                testID={`ext-setting-${extName()}-${setting().key}`}
                                accessibilityLabel={setting().title}
                                placeholder={setting().placeholder ?? setting().title}
                                value={draftFor(extName(), setting())}
                                onChange={e => setDraft(extName(), setting().key, e.value)}
                                onSubmit={() => void saveSetting(extName(), setting().key, draftFor(extName(), setting()))}
                                class={`flex-1 ${inputBase}`}
                              />
                              <Control
                                id={`ext-setting-save-${extName()}-${setting().key}`}
                                label="Save"
                                subject={setting().title}
                                disabled={busy()}
                                press={() => void saveSetting(extName(), setting().key, draftFor(extName(), setting()))}
                              />
                            </View>
                          </If>

                          <If when={kind() === "secret"}>
                            <View class="flex-row items-center gap-2">
                              <Input
                                testID={`ext-setting-${extName()}-${setting().key}`}
                                accessibilityLabel={setting().title}
                                placeholder={setting().placeholder ?? "Enter secret…"}
                                value={draftFor(extName(), setting())}
                                onChange={e => setDraft(extName(), setting().key, e.value)}
                                onSubmit={() => {
                                  const next = draftFor(extName(), setting()).trim();
                                  if (next) void saveSecret(extName(), setting().key, next);
                                }}
                                class={`flex-1 ${inputBase}`}
                              />
                              <Control
                                id={`ext-setting-save-${extName()}-${setting().key}`}
                                label="Save"
                                subject={setting().title}
                                disabled={busy() || !draftFor(extName(), setting()).trim()}
                                press={() => void saveSecret(extName(), setting().key, draftFor(extName(), setting()).trim())}
                              />
                              <If when={setting().hasSecret}>
                                <Control
                                  id={`ext-setting-remove-${extName()}-${setting().key}`}
                                  label="Remove"
                                  subject={setting().title}
                                  disabled={busy()}
                                  press={() => void saveSecret(extName(), setting().key, null)}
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

              <If when={isInstalled() && row().enabled && row().commands.length > 0}>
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
