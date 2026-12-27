import { Scroll, Text, View, cleanup, computed, resource, signal } from "nsh";
import { Button, Input } from "nsh/base";
import { Extensions } from "bip-native";
import {
  capabilities,
  profile,
  refresh as refreshProfile,
  type ExtensionSettingMeta,
  type ExtensionVerifyResult,
  type GuestExtension,
} from "../state/profile";
import { Choices, Control, DialogBox, Icon, IconButton, Toggle, type IconName } from "../ui";
import { cardSurface, inputBase } from "../ui/tokens";

type ExtensionsHost = typeof Extensions & {
  verify?: (target: string) => Promise<ExtensionVerifyResult>;
  install?: (source: string) => Promise<unknown>;
  update?: (name: string) => Promise<unknown>;
  setSetting?: (name: string, key: string, value: unknown) => Promise<void>;
  setSecret?: (name: string, key: string, value: string | null) => Promise<void>;
};

const host = Extensions as unknown as ExtensionsHost;

export const extensionsInstallOpen = signal(false);
export const extensionsRefreshTick = signal(0);
export const extensionsHasUpdates = signal(false);

export function triggerExtensionsRefresh() {
  extensionsRefreshTick.update(n => n + 1);
}

function diagnostic(error: unknown) {
  return String(error).replace(/^(Error: )+/, "");
}

function formatInterval(seconds: number): string {
  if (seconds >= 3600 && seconds % 3600 === 0) return `${seconds / 3600}h poll`;
  if (seconds >= 60 && seconds % 60 === 0) return `${seconds / 60}m poll`;
  return `${seconds}s poll`;
}

function extensionIcon(name: string): IconName {
  if (name === "ai-usage") return "gauge";
  if (name === "amp") return "bolt";
  return "puzzle";
}

function sourceLabel(source?: string): string {
  const lower = (source ?? "").toLowerCase();
  if (lower === "bundled") return "Built-in";
  if (lower === "git") return "Git";
  if (lower === "local") return "Local";
  if (lower === "user") return "Local";
  return source || "Local";
}

function conciseMeta(row: GuestExtension): string {
  const parts: string[] = [];
  const hasLauncher = row.launcher.length > 0 || (row.widgets?.some(w => w.surfaces.includes("launcher")) ?? false);
  const hasIsland = capabilities().supportsIsland
    && (row.island.length > 0 || (row.widgets?.some(w => w.surfaces.includes("island")) ?? false));
  if (hasLauncher) parts.push("Launcher");
  if (hasIsland) parts.push("Island");
  if (row.background.length > 0) parts.push(formatInterval(row.background[0]));
  if (row.commands.length > 0 && !hasLauncher && !hasIsland) {
    parts.push(`${row.commands.length} ${row.commands.length === 1 ? "command" : "commands"}`);
  }
  if (row.search) parts.push("Search");
  if (parts.length === 0) return row.error ? "Manifest error" : sourceLabel(row.source);
  return parts.join(" · ");
}

function formatVersion(version?: string | null): string {
  const trimmed = (version ?? "").trim();
  if (!trimmed) return "v1.0.0";
  return trimmed.startsWith("v") ? trimmed : `v${trimmed}`;
}

function availableDescription(row: GuestExtension): string {
  if (row.name === "amp") {
    return capabilities().supportsIsland ? "Agent threads for palette & island" : "Agent threads for palette";
  }
  return conciseMeta(row);
}

function choiceLabel(setting: ExtensionSettingMeta, opt: string): string {
  if (setting.title.includes("%") && /^\d+$/.test(opt)) return `${opt}%`;
  return opt;
}

function cleanSettingTitle(title: string): string {
  return title.replace(/\s*\(%\)\s*$/, "");
}

export function ExtensionsHeaderActions() {
  return (
    <View class="flex-row items-center gap-1.5">
      <IconButton
        id="settings-extensions-refresh"
        icon="refresh"
        size={13}
        tone="secondary"
        label="Refresh extensions"
        press={triggerExtensionsRefresh}
        class="border border-divider bg-secondary/50"
      />
      <Button
        testID="settings-extensions-install"
        accessibilityLabel="Install extension"
        selected={extensionsInstallOpen()}
        onPress={() => extensionsInstallOpen.update(v => !v)}
        class="h-7 px-2.5 rounded-[8px] bg-primary-soft border border-primary-border hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1"
      >
        <Icon name="plus" size={11} tone="primary" />
        <Text class="text-[12px] font-medium text-primary">Install</Text>
      </Button>
    </View>
  );
}

export function ExtensionsSettings() {
  const catalog = resource(
    () => [profile(), extensionsRefreshTick()] as const,
    async () => {
      const list = (await Extensions.list()) as GuestExtension[];
      extensionsHasUpdates.set(list.some(item => item.installed !== false && item.canUpdate));
      return list;
    },
  );

  const pending = signal(false);
  const failure = signal("");
  const expanded = signal<Record<string, boolean>>({});
  const expandedLogs = signal<Record<string, boolean>>({});
  const verifyResults = signal<Record<string, ExtensionVerifyResult>>({});
  const settingDrafts = signal<Record<string, string>>({});
  const reloading = signal<Record<string, boolean>>({});
  const installSource = signal("");
  const sourceVerify = signal<ExtensionVerifyResult>();
  const removing = signal<GuestExtension>();

  let disposed = false;
  const timers: ReturnType<typeof setTimeout>[] = [];
  cleanup(() => {
    disposed = true;
    timers.forEach(clearTimeout);
  });

  const installed = computed(() => (catalog() ?? []).filter(row => row.installed !== false));
  const available = computed(() => (catalog() ?? []).filter(row => row.installed === false));
  const busy = () => pending() || catalog.loading();
  const error = () => failure() || (catalog.error() ? diagnostic(catalog.error()) : "");

  const draftKey = (extName: string, key: string) => `${extName}:${key}`;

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

  async function syncCatalog() {
    await refreshProfile("extensions");
    if (!disposed) catalog.refetch();
  }

  async function toggleEnabled(row: GuestExtension, nextEnabled: boolean) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      Extensions.setEnabled(row.name, nextEnabled);
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(diagnostic(e));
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
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(diagnostic(e));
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
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(diagnostic(e));
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  async function installExtension(source: string, closePanel = false) {
    const trimmed = source.trim();
    if (!trimmed || busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof host.install !== "function") throw new Error("Install unavailable");
      await host.install(trimmed);
      if (!disposed && closePanel) {
        installSource.set("");
        sourceVerify.set(undefined);
        extensionsInstallOpen.set(false);
      }
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(diagnostic(e));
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
      const res = await host.verify(source);
      if (!disposed) sourceVerify.set(res);
    } catch (e) {
      if (!disposed) {
        sourceVerify.set({ ok: false, permissions: [], entries: 0, error: diagnostic(e) });
      }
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
      const res = await host.verify(name);
      if (!disposed) verifyResults.update(prev => ({ ...prev, [name]: res }));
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

  function reloadExtension(name: string) {
    Extensions.reload(name);
    reloading.update(prev => ({ ...prev, [name]: true }));
    const id = setTimeout(() => {
      if (!disposed) {
        reloading.update(prev => ({ ...prev, [name]: false }));
        catalog.refetch();
      }
    }, 1200);
    timers.push(id);
  }

  async function saveSetting(name: string, key: string, value: unknown) {
    if (busy()) return;
    pending.set(true);
    failure.set("");
    try {
      if (typeof host.setSetting !== "function") throw new Error("Settings unavailable");
      await host.setSetting(name, key, value);
      clearDraft(name, key);
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(diagnostic(e));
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
      await syncCatalog();
    } catch (e) {
      if (!disposed) failure.set(diagnostic(e));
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
      await syncCatalog();
    } catch (e) {
      if (!disposed) {
        removing.set(undefined);
        failure.set(diagnostic(e));
      }
    } finally {
      if (!disposed) pending.set(false);
    }
  }

  return (
    <View testID="settings-extensions-pane" class="gap-3.5">
      {/* Inline Install Tray */}
      <If when={extensionsInstallOpen()}>
        <View testID="settings-extensions-install-panel" class={`${cardSurface} p-3 gap-2.5`}>
          <View class="flex-row items-center gap-2">
            <Input
              testID="settings-extensions-install-input"
              accessibilityLabel="Extension folder path or Git URL"
              placeholder="Local path or https://… git URL"
              value={installSource()}
              onChange={e => {
                installSource.set(e.value);
                sourceVerify.set(undefined);
              }}
              onSubmit={() => void installExtension(installSource(), true)}
              class={`flex-1 ${inputBase}`}
            />
            <Control
              id="settings-extensions-verify-source"
              label="Verify"
              disabled={busy() || !installSource().trim()}
              press={() => void verifySource()}
            />
            <Control
              id="settings-extensions-install-submit"
              label="Install"
              disabled={busy() || !installSource().trim()}
              press={() => void installExtension(installSource(), true)}
            />
          </View>
          <If when={sourceVerify()}>
            {res => (
              <View
                testID="settings-extensions-verify-source-result"
                class={`px-2.5 py-1.5 rounded-[8px] bg-secondary border flex-row items-center gap-2 ${
                  res().ok ? "border-primary-border" : "border-destructive"
                }`}
              >
                <Icon name={res().ok ? "check" : "alert"} size={12} tone={res().ok ? "primary" : "destructive"} />
                <Text class={`flex-1 text-[11px] ${res().ok ? "text-foreground" : "text-destructive"}`}>
                  {res().ok
                    ? `${res().title || res().name || "Extension"} · ${res().entries} ${res().entries === 1 ? "entry" : "entries"}`
                    : (res().error || "Verification failed")}
                </Text>
              </View>
            )}
          </If>
        </View>
      </If>

      <If when={error()}>
        <View class="px-3 py-2 rounded-[10px] bg-secondary border border-destructive flex-row items-center gap-2">
          <Icon name="alert" size={13} tone="destructive" />
          <Text role="alert" class="flex-1 text-[12px] text-destructive">{error()}</Text>
        </View>
      </If>

      {/* Installed Extensions Card */}
      <If
        when={installed().length > 0}
        else={
          <If when={!busy()}>
            <View class={`${cardSurface} px-4 py-8 items-center gap-2`}>
              <Icon name="puzzle" size={20} tone="muted" />
              <Text class="text-[12px] text-muted-foreground">No extensions installed</Text>
            </View>
          </If>
        }
      >
        <View testID="settings-extensions-installed" class={`${cardSurface} overflow-hidden`}>
          <Each of={installed()} key={row => row.name}>
            {(row, index) => {
              const isOpen = () => !!expanded()[row().name];
              const isRunning = () => Boolean(row().running);
              const isLogsOpen = () => !!expandedLogs()[row().name];
              const settingsList = () => row().settings ?? [];
              const logs = () => row().logs ?? [];
              const verifyBanner = () => verifyResults()[row().name];
              const isAccent = () => row().enabled && row().approved && row().name === "ai-usage";

              return (
                <View
                  testID={`settings-ext-row-${row().name}`}
                  class={`px-3.5 py-3 gap-2.5 ${index() === installed().length - 1 ? "" : "border-b border-divider"}`}
                >
                  {/* Primary Scannable Row */}
                  <View class="flex-row items-center justify-between gap-3">
                    <Button
                      testID={`settings-ext-expand-${row().name}`}
                      accessibilityLabel={`${isOpen() ? "Collapse" : "Expand"} ${row().title}`}
                      expanded={isOpen()}
                      onPress={() => expanded.update(prev => ({ ...prev, [row().name]: !prev[row().name] }))}
                      class="flex-1 min-w-0 flex-row items-center gap-3 rounded-[8px] focus-visible:bg-accent"
                    >
                      <View
                        class={`size-[30px] rounded-[8px] border items-center justify-center ${
                          isAccent()
                            ? "bg-primary-soft border-primary-border"
                            : "bg-secondary border-divider"
                        }`}
                      >
                        <Icon
                          name={extensionIcon(row().name)}
                          size={15}
                          tone={row().error ? "destructive" : isAccent() ? "primary" : "secondary"}
                        />
                      </View>
                      <View class="flex-1 min-w-0 gap-0.5">
                        <View class="flex-row items-center gap-2">
                          <Text class="text-[13.5px] font-medium text-foreground line-clamp-1">
                            {row().title}
                          </Text>
                          <Text
                            testID={`settings-ext-version-${row().name}`}
                            class="text-[11px] tabular-nums text-muted-foreground"
                          >
                            {formatVersion(row().version)}
                          </Text>
                          <View
                            testID={`settings-ext-status-${row().name}`}
                            class="flex-row items-center gap-1"
                          >
                            <View
                              class={`size-1.5 rounded-full ${
                                row().error
                                  ? "bg-destructive"
                                  : isRunning()
                                    ? "bg-success"
                                    : "bg-muted-foreground/45"
                              }`}
                            />
                            <Text
                              class={`text-[11px] ${
                                row().error
                                  ? "text-destructive"
                                  : isRunning()
                                    ? "text-success"
                                    : "text-muted-foreground"
                              }`}
                            >
                              {row().error ? "Error" : isRunning() ? "Running" : "Idle"}
                            </Text>
                          </View>
                        </View>
                        <Text class="text-[11.5px] text-muted-foreground line-clamp-1">
                          {conciseMeta(row())}
                        </Text>
                      </View>
                    </Button>

                    {/* Essential Right Controls: Update, Approve, Delete, Toggle, Chevron */}
                    <View class="flex-row items-center gap-1.5">
                      <If when={row().canUpdate}>
                        <Button
                          testID={`settings-ext-update-${row().name}`}
                          accessibilityLabel={`Update ${row().title}`}
                          disabled={busy()}
                          onPress={() => void updateExtension(row().name)}
                          class="h-6 px-2 rounded-[7px] bg-primary-soft border border-primary-border hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1 disabled:opacity-50"
                        >
                          <Icon name="arrow-up" size={11} tone="primary" />
                          <Text class="text-[11px] font-medium text-primary">Update</Text>
                        </Button>
                      </If>

                      <If when={!row().approved && row().permissions.length > 0}>
                        <Button
                          testID={`settings-ext-approve-${row().name}`}
                          accessibilityLabel={`Approve ${row().title}`}
                          disabled={busy()}
                          onPress={() => void changeAccess(row(), true)}
                          class="h-6 px-2 rounded-[7px] bg-primary-soft border border-primary-border hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1 disabled:opacity-50"
                        >
                          <Icon name="check" size={11} tone="primary" />
                          <Text class="text-[11px] font-medium text-primary">Approve</Text>
                        </Button>
                      </If>

                      <If when={!row().bundled}>
                        <IconButton
                          id={`settings-ext-delete-${row().name}`}
                          icon="trash"
                          size={13}
                          tone="muted"
                          label={`Delete ${row().title}`}
                          disabled={busy()}
                          press={() => removing.set(row())}
                        />
                      </If>

                      <Toggle
                        id={`settings-ext-toggle-${row().name}`}
                        label={`${row().enabled ? "Disable" : "Enable"} ${row().title}`}
                        checked={row().enabled}
                        disabled={busy() || (!row().approved && row().permissions.length > 0)}
                        set={next => void toggleEnabled(row(), next)}
                      />

                      <IconButton
                        id={`settings-ext-chevron-${row().name}`}
                        icon={isOpen() ? "chevron-down" : "chevron-right"}
                        size={13}
                        tone="muted"
                        label={`${isOpen() ? "Collapse" : "Expand"} ${row().title}`}
                        press={() => expanded.update(prev => ({ ...prev, [row().name]: !prev[row().name] }))}
                        class="size-6"
                      />
                    </View>
                  </View>

                  {/* Collapsible Inline Settings & Maintenance Drawer */}
                  <If when={isOpen()}>
                    <View
                      testID={`settings-ext-drawer-${row().name}`}
                      class="rounded-[10px] bg-surface-subtle border border-divider px-3.5 py-2.5 gap-2.5"
                    >
                      <Each of={settingsList()} key={s => s.key}>
                        {(setting, sIdx) => {
                          const extName = () => row().name;
                          const kind = () => setting().kind;
                          const choiceOptions = () =>
                            Object.fromEntries(
                              (setting().options ?? []).map(opt => [opt, choiceLabel(setting(), opt)]),
                            );
                          return (
                            <View
                              class={`flex-row items-center justify-between gap-3 ${
                                sIdx() > 0 ? "pt-2.5 border-t border-divider" : ""
                              }`}
                            >
                              <Text class="text-[12.5px] text-secondary-foreground line-clamp-1">
                                {cleanSettingTitle(setting().title)}
                              </Text>

                              <If when={kind() === "bool"}>
                                <Toggle
                                  id={`settings-ext-setting-${extName()}-${setting().key}`}
                                  label={setting().title}
                                  checked={Boolean(setting().value ?? setting().defaultValue)}
                                  disabled={busy()}
                                  set={val => void saveSetting(extName(), setting().key, val)}
                                />
                              </If>

                              <If when={kind() === "choice"}>
                                <Choices
                                  id={`settings-ext-setting-${extName()}-${setting().key}`}
                                  options={choiceOptions()}
                                  value={String(setting().value ?? setting().defaultValue ?? setting().options?.[0] ?? "")}
                                  set={val => void saveSetting(extName(), setting().key, val)}
                                />
                              </If>

                              <If when={kind() === "string"}>
                                <Input
                                  testID={`settings-ext-setting-${extName()}-${setting().key}`}
                                  accessibilityLabel={setting().title}
                                  placeholder={setting().placeholder ?? setting().title}
                                  value={draftFor(extName(), setting())}
                                  onChange={e => setDraft(extName(), setting().key, e.value)}
                                  onSubmit={() => void saveSetting(extName(), setting().key, draftFor(extName(), setting()))}
                                  class={`w-[216px] ${inputBase}`}
                                />
                              </If>

                              <If when={kind() === "secret"}>
                                <View class="w-[216px] h-7 px-2 rounded-[7px] bg-input border border-divider flex-row items-center gap-1.5">
                                  <If when={setting().hasSecret}>
                                    <Icon name="lock" size={11} tone="success" />
                                  </If>
                                  <Input
                                    testID={`settings-ext-setting-${extName()}-${setting().key}`}
                                    accessibilityLabel={setting().title}
                                    placeholder={setting().hasSecret ? "••••••••••••" : (setting().placeholder ?? "Enter key…")}
                                    value={draftFor(extName(), setting())}
                                    onChange={e => setDraft(extName(), setting().key, e.value)}
                                    onSubmit={() => {
                                      const next = draftFor(extName(), setting()).trim();
                                      if (next) void saveSecret(extName(), setting().key, next);
                                    }}
                                    class="flex-1 h-full text-[11.5px] text-foreground placeholder:text-muted-foreground"
                                  />
                                  <If when={setting().hasSecret}>
                                    <IconButton
                                      id={`settings-ext-secret-clear-${extName()}-${setting().key}`}
                                      icon="x"
                                      size={11}
                                      tone="muted"
                                      label={`Clear ${setting().title}`}
                                      disabled={busy()}
                                      press={() => void saveSecret(extName(), setting().key, null)}
                                      class="size-5"
                                    />
                                  </If>
                                </View>
                              </If>
                            </View>
                          );
                        }}
                      </Each>

                      <If when={verifyBanner()}>
                        {res => (
                          <View
                            testID={`settings-ext-verify-result-${row().name}`}
                            class={`px-2.5 py-1.5 rounded-[8px] bg-secondary border flex-row items-center gap-2 ${
                              res().ok ? "border-primary-border" : "border-destructive"
                            }`}
                          >
                            <Icon name={res().ok ? "check" : "alert"} size={12} tone={res().ok ? "primary" : "destructive"} />
                            <Text class={`flex-1 text-[11px] ${res().ok ? "text-foreground" : "text-destructive"}`}>
                              {res().ok
                                ? `Verified · ${res().entries} ${res().entries === 1 ? "entry" : "entries"}`
                                : (res().error || "Verification failed")}
                            </Text>
                            <IconButton
                              id={`settings-ext-verify-dismiss-${row().name}`}
                              icon="x"
                              size={11}
                              tone="muted"
                              label="Dismiss"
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

                      <If when={row().error}>
                        <View class="px-2.5 py-1.5 rounded-[8px] bg-secondary border border-destructive flex-row items-center gap-2">
                          <Icon name="alert" size={12} tone="destructive" />
                          <Text class="flex-1 text-[11px] text-destructive select-text">{diagnostic(row().error)}</Text>
                        </View>
                      </If>

                      <If when={isLogsOpen()}>
                        <View
                          testID={`settings-ext-logs-${row().name}`}
                          class="px-2.5 py-2 rounded-[8px] bg-secondary border border-divider"
                        >
                          <If
                            when={logs().length > 0}
                            else={<Text class="text-[11px] text-muted-foreground">No runtime logs yet</Text>}
                          >
                            <Scroll class="max-h-32" contentClass="gap-1">
                              <Each of={logs()}>
                                {line => (
                                  <Text class="text-[11px] text-secondary-foreground select-text">{line()}</Text>
                                )}
                              </Each>
                            </Scroll>
                          </If>
                        </View>
                      </If>

                      {/* Quiet Utility Bar */}
                      <View
                        class={`flex-row items-center justify-between gap-2 ${
                          settingsList().length > 0 || verifyBanner() || row().error || isLogsOpen()
                            ? "pt-2.5 border-t border-divider"
                            : ""
                        }`}
                      >
                        <View class="flex-row items-center gap-3.5">
                          <Button
                            testID={`settings-ext-verify-${row().name}`}
                            accessibilityLabel={`Verify ${row().title}`}
                            disabled={busy()}
                            onPress={() => void verifyExtension(row().name)}
                            class="flex-row items-center gap-1.5 rounded-[5px] hover:bg-secondary focus-visible:bg-accent px-1 py-0.5 disabled:opacity-50"
                          >
                            <Icon name="check" size={12} tone="secondary" />
                            <Text class="text-[11.5px] text-secondary-foreground">Verify</Text>
                          </Button>
                          <Button
                            testID={`settings-ext-reload-${row().name}`}
                            accessibilityLabel={`Reload ${row().title}`}
                            disabled={busy() || !row().enabled || !!reloading()[row().name]}
                            onPress={() => reloadExtension(row().name)}
                            class="flex-row items-center gap-1.5 rounded-[5px] hover:bg-secondary focus-visible:bg-accent px-1 py-0.5 disabled:opacity-50"
                          >
                            <Icon name="refresh" size={12} tone="secondary" />
                            <Text class="text-[11.5px] text-secondary-foreground">
                              {reloading()[row().name] ? "Reloading…" : "Reload"}
                            </Text>
                          </Button>
                          <Button
                            testID={`settings-ext-logs-toggle-${row().name}`}
                            accessibilityLabel={`Toggle logs for ${row().title}`}
                            onPress={() => expandedLogs.update(prev => ({ ...prev, [row().name]: !prev[row().name] }))}
                            class="flex-row items-center gap-1.5 rounded-[5px] hover:bg-secondary focus-visible:bg-accent px-1 py-0.5"
                          >
                            <Icon name="terminal" size={12} tone={isLogsOpen() ? "primary" : "secondary"} />
                            <Text class={`text-[11.5px] ${isLogsOpen() ? "text-primary" : "text-secondary-foreground"}`}>
                              {logs().length > 0 ? `Logs (${logs().length})` : "Logs"}
                            </Text>
                          </Button>
                          <If when={!row().bundled && row().approved && row().permissions.length > 0}>
                            <Button
                              testID={`settings-ext-revoke-${row().name}`}
                              accessibilityLabel={`Revoke permissions for ${row().title}`}
                              disabled={busy()}
                              onPress={() => void changeAccess(row(), false)}
                              class="flex-row items-center gap-1.5 rounded-[5px] hover:bg-secondary focus-visible:bg-accent px-1 py-0.5 disabled:opacity-50"
                            >
                              <Icon name="lock" size={12} tone="muted" />
                              <Text class="text-[11.5px] text-muted-foreground">Revoke</Text>
                            </Button>
                          </If>
                        </View>
                        <Text class="text-[11px] text-muted-foreground">{sourceLabel(row().source)}</Text>
                      </View>
                    </View>
                  </If>
                </View>
              );
            }}
          </Each>
        </View>
      </If>

      {/* Optional Bundled Extensions (zero redundant section heading) */}
      <If when={available().length > 0}>
        <View testID="settings-extensions-available" class={`${cardSurface} overflow-hidden`}>
          <Each of={available()} key={row => row.name}>
            {(row, index) => (
              <View
                testID={`settings-ext-available-${row().name}`}
                class={`px-3.5 py-3 flex-row items-center justify-between gap-3 ${
                  index() === available().length - 1 ? "" : "border-b border-divider"
                }`}
              >
                <View class="flex-1 min-w-0 flex-row items-center gap-3">
                  <View class="size-[30px] rounded-[8px] bg-secondary border border-divider items-center justify-center">
                    <Icon name={extensionIcon(row().name)} size={15} tone="muted" />
                  </View>
                  <View class="flex-1 min-w-0 gap-0.5">
                    <View class="flex-row items-center gap-2">
                      <Text class="text-[13.5px] font-medium text-foreground line-clamp-1">{row().title}</Text>
                      <Text class="text-[11px] tabular-nums text-muted-foreground">
                        {formatVersion(row().version)}
                      </Text>
                    </View>
                    <Text class="text-[11.5px] text-muted-foreground line-clamp-1">
                      {availableDescription(row())}
                    </Text>
                  </View>
                </View>

                <Button
                  testID={`settings-ext-install-${row().name}`}
                  accessibilityLabel={`Install ${row().title}`}
                  disabled={busy()}
                  onPress={() => void installExtension(`bundled:${row().name}`)}
                  class="h-7 px-3 rounded-[8px] bg-primary-soft border border-primary-border hover:bg-accent focus-visible:bg-accent items-center justify-center disabled:opacity-50"
                >
                  <Text class="text-[12px] font-medium text-primary">Install</Text>
                </Button>
              </View>
            )}
          </Each>
        </View>
      </If>

      <DialogBox
        id="settings-remove-extension-dialog"
        open={!!removing()}
        title={`Delete ${removing()?.title ?? "extension"}?`}
        description={`This permanently removes "${removing()?.name ?? ""}" and stops its runtime.`}
        destructive
        onClose={() => { if (!pending()) removing.set(undefined); }}
        actions={
          <>
            <Control
              id="settings-remove-extension-cancel"
              label="Cancel"
              disabled={busy()}
              press={() => removing.set(undefined)}
            />
            <Button
              testID="settings-remove-extension-confirm"
              accessibilityLabel={`Confirm delete ${removing()?.title ?? "extension"}`}
              disabled={busy()}
              onPress={() => void confirmRemove()}
              class="h-7 px-2.5 rounded-[8px] border border-destructive bg-secondary hover:bg-accent focus-visible:bg-accent items-center justify-center disabled:opacity-50"
            >
              <Text class="text-[12px] font-medium text-destructive">Delete</Text>
            </Button>
          </>
        }
      />
    </View>
  );
}
