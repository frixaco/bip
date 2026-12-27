import { Text, View, signal } from "nsh";
import { Button, Input } from "nsh/base";
import {
  extensionDiagnostic,
  extensionSourceLabel,
  extensionsHasUpdates,
  extensionsInstallOpen,
  extensionsRefreshTick,
  triggerExtensionsRefresh,
  useExtensionManager,
} from "../state/extensions";
import {
  capabilities,
  refresh as refreshProfile,
  type ExtensionSettingMeta,
  type GuestExtension,
} from "../state/profile";
import { Choices, Control, Icon, IconButton, Toggle, type IconName } from "../ui";
import {
  ExtensionLogsDrawer,
  ExtensionRemoveDialog,
  ExtensionVerifyBanner,
} from "../ui/ExtensionParts";
import { cardSurface, inputBase } from "../ui/tokens";

export { extensionsHasUpdates, extensionsInstallOpen, extensionsRefreshTick, triggerExtensionsRefresh };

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
  if (parts.length === 0) return row.error ? "Manifest error" : extensionSourceLabel(row.source);
  return parts.join(" · ");
}

function formatVersion(version?: string | null): string {
  const trimmed = (version ?? "").trim();
  if (!trimmed) return "v1.0.0";
  return trimmed.startsWith("v") ? trimmed : `v${trimmed}`;
}

function availableDescription(row: GuestExtension): string {
  if (row.name === "amp") return "Agent threads";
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
  const mgr = useExtensionManager({
    onSync: async () => { await refreshProfile("extensions"); },
    refreshTick: extensionsRefreshTick,
  });

  const expanded = signal<Record<string, boolean>>({});
  const expandedLogs = signal<Record<string, boolean>>({});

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
              value={mgr.installSource()}
              onChange={e => {
                mgr.installSource.set(e.value);
                mgr.sourceVerify.set(undefined);
              }}
              onSubmit={() => void mgr.installExtension(mgr.installSource(), () => extensionsInstallOpen.set(false))}
              class={`flex-1 ${inputBase}`}
            />
            <Control
              id="settings-extensions-verify-source"
              label="Verify"
              disabled={mgr.busy() || !mgr.installSource().trim()}
              press={() => void mgr.verifySource()}
            />
            <Control
              id="settings-extensions-install-submit"
              label="Install"
              disabled={mgr.busy() || !mgr.installSource().trim()}
              press={() => void mgr.installExtension(mgr.installSource(), () => extensionsInstallOpen.set(false))}
            />
          </View>
          <If when={mgr.sourceVerify()}>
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

      <If when={mgr.error()}>
        <View class="px-3 py-2 rounded-[10px] bg-secondary border border-destructive flex-row items-center gap-2">
          <Icon name="alert" size={13} tone="destructive" />
          <Text role="alert" class="flex-1 text-[12px] text-destructive">{mgr.error()}</Text>
        </View>
      </If>

      {/* Installed Extensions Card */}
      <If
        when={mgr.installed().length > 0}
        else={
          <If when={!mgr.busy()}>
            <View class={`${cardSurface} px-4 py-8 items-center gap-2`}>
              <Icon name="puzzle" size={20} tone="muted" />
              <Text class="text-[12px] text-muted-foreground">No extensions installed</Text>
            </View>
          </If>
        }
      >
        <View testID="settings-extensions-installed" class={`${cardSurface} overflow-hidden`}>
          <Each of={mgr.installed()} key={row => row.name}>
            {(row, index) => {
              const isOpen = () => !!expanded()[row().name];
              const isRunning = () => Boolean(row().running);
              const isLogsOpen = () => !!expandedLogs()[row().name];
              const settingsList = () => row().settings ?? [];
              const logs = () => row().logs ?? [];
              const verifyBanner = () => mgr.verifyResults()[row().name];
              const isAccent = () => row().enabled && row().approved && row().name === "ai-usage";

              return (
                <View
                  testID={`settings-ext-row-${row().name}`}
                  class={`px-3.5 py-3 gap-2.5 ${index() === mgr.installed().length - 1 ? "" : "border-b border-divider"}`}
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
                          disabled={mgr.busy()}
                          onPress={() => void mgr.updateExtension(row().name)}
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
                          disabled={mgr.busy()}
                          onPress={() => void mgr.changeAccess(row(), true)}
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
                          disabled={mgr.busy()}
                          press={() => mgr.removing.set(row())}
                        />
                      </If>

                      <Toggle
                        id={`settings-ext-toggle-${row().name}`}
                        label={`${row().enabled ? "Disable" : "Enable"} ${row().title}`}
                        checked={row().enabled}
                        disabled={mgr.busy() || (!row().approved && row().permissions.length > 0)}
                        set={next => void mgr.refreshAll(row(), next)}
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
                                  disabled={mgr.busy()}
                                  set={val => void mgr.saveSetting(extName(), setting().key, val)}
                                />
                              </If>

                              <If when={kind() === "choice"}>
                                <Choices
                                  id={`settings-ext-setting-${extName()}-${setting().key}`}
                                  options={choiceOptions()}
                                  value={String(setting().value ?? setting().defaultValue ?? setting().options?.[0] ?? "")}
                                  set={val => void mgr.saveSetting(extName(), setting().key, val)}
                                />
                              </If>

                              <If when={kind() === "string"}>
                                <Input
                                  testID={`settings-ext-setting-${extName()}-${setting().key}`}
                                  accessibilityLabel={setting().title}
                                  placeholder={setting().placeholder ?? setting().title}
                                  value={mgr.draftFor(extName(), setting())}
                                  onChange={e => mgr.setDraft(extName(), setting().key, e.value)}
                                  onSubmit={() => void mgr.saveSetting(extName(), setting().key, mgr.draftFor(extName(), setting()))}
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
                                    value={mgr.draftFor(extName(), setting())}
                                    onChange={e => mgr.setDraft(extName(), setting().key, e.value)}
                                    onSubmit={() => {
                                      const next = mgr.draftFor(extName(), setting()).trim();
                                      if (next) void mgr.saveSecret(extName(), setting().key, next);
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
                                      disabled={mgr.busy()}
                                      press={() => void mgr.saveSecret(extName(), setting().key, null)}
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
                          <ExtensionVerifyBanner
                            id={`settings-ext-verify-result-${row().name}`}
                            dismissId={`settings-ext-verify-dismiss-${row().name}`}
                            dismissLabel="Dismiss"
                            result={res()}
                            onDismiss={() => mgr.dismissVerify(row().name)}
                          />
                        )}
                      </If>

                      <If when={row().error}>
                        <View class="px-2.5 py-1.5 rounded-[8px] bg-secondary border border-destructive flex-row items-center gap-2">
                          <Icon name="alert" size={12} tone="destructive" />
                          <Text class="flex-1 text-[11px] text-destructive select-text">{extensionDiagnostic(row().error)}</Text>
                        </View>
                      </If>

                      <If when={isLogsOpen()}>
                        <ExtensionLogsDrawer
                          id={`settings-ext-logs-${row().name}`}
                          extName={row().name}
                          logs={logs()}
                          maxHeightClass="max-h-32"
                        />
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
                            disabled={mgr.busy()}
                            onPress={() => void mgr.verifyExtension(row().name)}
                            class="flex-row items-center gap-1.5 rounded-[5px] hover:bg-secondary focus-visible:bg-accent px-1 py-0.5 disabled:opacity-50"
                          >
                            <Icon name="check" size={12} tone="secondary" />
                            <Text class="text-[11.5px] text-secondary-foreground">Verify</Text>
                          </Button>
                          <Button
                            testID={`settings-ext-reload-${row().name}`}
                            accessibilityLabel={`Reload ${row().title}`}
                            disabled={mgr.busy() || !row().enabled || !!mgr.reloading()[row().name]}
                            onPress={() => mgr.reloadExtension(row().name)}
                            class="flex-row items-center gap-1.5 rounded-[5px] hover:bg-secondary focus-visible:bg-accent px-1 py-0.5 disabled:opacity-50"
                          >
                            <Icon name="refresh" size={12} tone="secondary" />
                            <Text class="text-[11.5px] text-secondary-foreground">
                              {mgr.reloading()[row().name] ? "Reloading…" : "Reload"}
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
                              disabled={mgr.busy()}
                              onPress={() => void mgr.changeAccess(row(), false)}
                              class="flex-row items-center gap-1.5 rounded-[5px] hover:bg-secondary focus-visible:bg-accent px-1 py-0.5 disabled:opacity-50"
                            >
                              <Icon name="lock" size={12} tone="muted" />
                              <Text class="text-[11.5px] text-muted-foreground">Revoke</Text>
                            </Button>
                          </If>
                        </View>
                        <Text class="text-[11px] text-muted-foreground">{extensionSourceLabel(row().source)}</Text>
                      </View>
                    </View>
                  </If>
                </View>
              );
            }}
          </Each>
        </View>
      </If>

      {/* Optional Bundled Extensions */}
      <If when={mgr.available().length > 0}>
        <View testID="settings-extensions-available" class={`${cardSurface} overflow-hidden`}>
          <Each of={mgr.available()} key={row => row.name}>
            {(row, index) => (
              <View
                testID={`settings-ext-available-${row().name}`}
                class={`px-3.5 py-3 flex-row items-center justify-between gap-3 ${
                  index() === mgr.available().length - 1 ? "" : "border-b border-divider"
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
                  disabled={mgr.busy()}
                  onPress={() => void mgr.installExtension(`bundled:${row().name}`)}
                  class="h-7 px-3 rounded-[8px] bg-primary-soft border border-primary-border hover:bg-accent focus-visible:bg-accent items-center justify-center disabled:opacity-50"
                >
                  <Text class="text-[12px] font-medium text-primary">Install</Text>
                </Button>
              </View>
            )}
          </Each>
        </View>
      </If>

      <ExtensionRemoveDialog
        id="settings-remove-extension-dialog"
        cancelId="settings-remove-extension-cancel"
        confirmId="settings-remove-extension-confirm"
        verb="Delete"
        target={mgr.removing()}
        description={`This permanently removes "${mgr.removing()?.name ?? ""}" and stops its runtime.`}
        busy={mgr.busy()}
        pending={mgr.pending()}
        onCancel={() => mgr.removing.set(undefined)}
        onConfirm={() => void mgr.confirmRemove()}
      />
    </View>
  );
}
