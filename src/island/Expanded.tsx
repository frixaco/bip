import { Scroll, Text, View, cleanup, computed, keymap, resource, signal, type JSX } from "nsh";
import { Button } from "nsh/base";
import { Menu, revealPath } from "nsh/desktop";
import { Bip, ExtensionSurface, FileDragSource } from "bip-native";
import { limitStatus, resetTime, type Limit } from "../state/limits";
import { poll, type SharedFeed } from "../state/media";
import { power, runPower } from "../state/power";
import { profile } from "../state/profile";
import { Icon, IconButton, Ring, type IconName } from "../ui";

export type Provider = { id: string; name: string; limits: SharedFeed<Limit[]>; reset: () => boolean };
export type Activity = {
  id: string;
  title: string;
  progress: number | null;
  when: string | null;
  finished: boolean;
  agent?: "working" | "waiting" | "finished";
};
export type IslandModuleId = "ai_limits" | "servers" | "shelf";

type Server = { id: string; name: string; pid: number; port: number | null; url: string | null };
type FileRef = { id: number; name: string; path: string; available: boolean };

export const DEFAULT_MODULES: readonly IslandModuleId[] = ["ai_limits", "servers", "shelf"];
export const feedback = "focus-visible:bg-on-blackout/15 active:opacity-75";
export const label = "text-on-blackout text-[12px] line-clamp-1";
const tileSurface = "bg-island-tile border border-island-border rounded-[16px]";
const tileHeading = "text-[11px] font-medium text-on-blackout/45 line-clamp-1";
const warningText = "text-destructive text-[11px] line-clamp-2";

const IMAGE_EXTENSIONS = new Set(["png", "jpg", "jpeg", "webp", "gif", "svg", "heic", "heif", "avif", "bmp"]);
const SHORT_DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const;

export function activityStatus(item: Activity) {
  if (item.agent === "waiting") return "Needs approval";
  if (item.agent === "working") return "Working";
  if (item.finished) return "Done";
  return item.progress === null ? "Active" : `${Math.round(100 * item.progress)}%`;
}

export function remainingPercent(limit: Limit): number {
  const value = 100 - limit.used;
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(100, Math.round(value)));
}

function windowName(name: string): string {
  const token = name.match(/(?:^| )(\d+[mhd])$/i)?.[1] ?? name.trim();
  if (token.toLowerCase() === "7d" || token.toLowerCase() === "weekly") return "Weekly";
  return token;
}

function formatReset(reset: number | null): string {
  if (reset === null) return "Not started";
  const now = Date.now();
  const diffMs = reset * 1000 - now;
  if (diffMs <= 0) return "Resetting";
  if (diffMs < 60_000) return "Resets <1m";
  if (diffMs < 3_600_000) return `Resets in ${Math.ceil(diffMs / 60_000)}m`;
  if (diffMs < 24 * 3_600_000) {
    const totalMinutes = Math.round(diffMs / 60_000);
    const hours = Math.floor(totalMinutes / 60);
    const minutes = totalMinutes % 60;
    const span = minutes > 0 ? `${hours}h ${minutes}m` : `${hours}h`;
    return `Resets in ${span}`;
  }
  const date = new Date(reset * 1000);
  if (diffMs < 7 * 24 * 3_600_000) {
    return `Resets ${SHORT_DAYS[date.getDay()]}`;
  }
  return `Resets ${resetTime(reset)}`;
}

function fileIcon(name: string): IconName {
  const dot = name.lastIndexOf(".");
  if (dot > 0 && IMAGE_EXTENSIONS.has(name.slice(dot + 1).toLowerCase())) return "image";
  return "file";
}

export function layoutRows(
  modules: readonly string[],
  visible: Record<IslandModuleId, boolean>,
): IslandModuleId[][] {
  const seen = new Set<IslandModuleId>();
  const active: IslandModuleId[] = [];
  for (const id of modules) {
    if ((id === "ai_limits" || id === "servers" || id === "shelf") && visible[id] && !seen.has(id)) {
      seen.add(id);
      active.push(id);
    }
  }
  const rows: IslandModuleId[][] = [];
  for (const id of active) {
    const last = rows[rows.length - 1];
    if (id !== "shelf" && last && last.length === 1 && last[0] !== "shelf") {
      last.push(id);
    } else {
      rows.push([id]);
    }
  }
  return rows;
}

function AiLimitsTile(p: {
  providers: Provider[];
  usageEnabled: () => boolean;
  limitWarning: number;
  settings: () => void;
  perform: (action: Promise<unknown>) => void;
}) {
  const lowThreshold = () => Math.max(40, 100 - p.limitWarning);
  return (
    <View testID="island-tile-ai-limits" class={`flex-1 min-w-0 h-[164px] p-3.5 gap-2.5 ${tileSurface}`}>
      <Text class={tileHeading}>AI Limits Remaining</Text>
      <If
        when={p.usageEnabled()}
        else={
          <Button
            testID="island-enable-limits"
            accessibilityLabel="Enable AI limits in Settings"
            onPress={p.settings}
            class={`flex-1 rounded-[10px] items-center justify-center gap-1 px-3 hover:bg-on-blackout/5 ${feedback}`}
          >
            <Text class="text-[12px] font-medium text-on-blackout/80">Codex · Antigravity</Text>
            <Text class="text-[11px] text-on-blackout/45">Enable in Settings</Text>
          </Button>
        }
      >
        <View class="flex-1 justify-center gap-3">
          <Each of={p.providers} key={entry => entry.id}>
            {entry => {
              const limits = () => entry().limits() ?? [];
              const primary = () => limits()[0];
              const secondary = () => limits()[1];
              const hasData = () => limits().length > 0;
              const rem = () => (primary() ? remainingPercent(primary()!) : 0);
              const isLow = () =>
                !!primary() && (primary()!.used >= p.limitWarning || rem() <= lowThreshold());
              const subtitle = () => {
                if (primary()) {
                  const base = formatReset(primary()!.reset);
                  if (secondary()?.reset) {
                    const secDate = new Date(secondary()!.reset! * 1000);
                    return `${base} · ${SHORT_DAYS[secDate.getDay()]}`;
                  }
                  return base;
                }
                if (entry().limits.loading()) return "Checking…";
                if (entry().limits.error()) return limitStatus(entry().limits.error());
                return "Unavailable";
              };
              const rightLabel = () => {
                if (secondary()) {
                  return `${remainingPercent(secondary()!)}% ${windowName(secondary()!.name).toLowerCase()}`;
                }
                if (primary()) return windowName(primary()!.name);
                return "";
              };
              return (
                <Button
                  testID={`island-${entry().id}`}
                  accessibilityLabel={
                    hasData()
                      ? `${entry().name}: ${rem()}% remaining. ${subtitle()}`
                      : `${entry().name}: ${subtitle()}`
                  }
                  onPress={() => p.perform(Bip.provider(entry().id))}
                  class={`flex-row items-center gap-3 rounded-[10px] px-1.5 py-1 hover:bg-on-blackout/5 ${feedback}`}
                >
                  <Ring
                    testID={`island-ring-${entry().id}`}
                    percent={hasData() ? rem() : 0}
                    size={38}
                    strokeWidth={3}
                    tone={!hasData() ? "muted" : isLow() ? "primary" : "on-blackout"}
                    trackTone="island-border"
                    label={hasData() ? `${rem()}%` : entry().limits.loading() ? "…" : "—"}
                    accessibilityLabel={hasData() ? `${entry().name} ${rem()}% remaining` : entry().name}
                  />
                  <View class="flex-1 min-w-0 gap-0.5">
                    <View class="flex-row items-center justify-between gap-2">
                      <Text class="text-[13px] font-medium text-on-blackout line-clamp-1">
                        {entry().name}
                      </Text>
                      <If when={rightLabel()}>
                        {text => (
                          <Text class="text-[11px] text-on-blackout/55 tabular-nums line-clamp-1">
                            {text()}
                          </Text>
                        )}
                      </If>
                    </View>
                    <Text class="text-[11px] text-on-blackout/45 line-clamp-1">{subtitle()}</Text>
                  </View>
                </Button>
              );
            }}
          </Each>
        </View>
      </If>
    </View>
  );
}

function ServersTile(p: {
  servers: () => Server[] | undefined;
  loading: () => boolean;
  error: () => unknown;
  open: (id: string) => void;
  copyUrl: (url: string) => void;
  stop: (id: string, force?: boolean) => void;
  perform: (action: Promise<unknown>) => void;
}) {
  const count = () => p.servers()?.length ?? 0;
  return (
    <View testID="island-tile-servers" class={`flex-1 min-w-0 h-[164px] p-3.5 gap-2 ${tileSurface}`}>
      <View class="flex-row items-center justify-between gap-2">
        <Text class={tileHeading}>Servers</Text>
        <If when={count() > 0}>
          <Text testID="island-servers-count" class="text-[11px] text-on-blackout/45 tabular-nums">
            {String(count())}
          </Text>
        </If>
      </View>
      <If
        when={count() > 0}
        else={
          <View class="flex-1 items-center justify-center">
            <Text class="text-[12px] text-on-blackout/45">
              {p.loading() ? "Checking…" : p.error() ? "Unavailable" : "No servers"}
            </Text>
          </View>
        }
      >
        <Scroll
          testID="island-servers-list"
          accessibilityLabel="Dev servers"
          class="flex-1"
          contentClass="gap-1.5"
        >
          <Each of={p.servers()} key={row => row.id}>
            {row => (
              <View
                testID={`island-server-row-${row().id}`}
                class="h-8 rounded-[9px] bg-on-blackout/5 hover:bg-on-blackout/10 flex-row items-center gap-1 pl-2.5 pr-1"
                onContextMenu={e => {
                  const { id, name, url } = row();
                  const items = [];
                  if (url) items.push({ label: `Copy ${url}`, onSelect: () => p.copyUrl(url) });
                  items.push({ label: `Force Stop ${name}…`, onSelect: () => p.stop(id, true) });
                  p.perform(Menu.popup(items, e.pagePosition));
                }}
              >
                <Button
                  testID={`server-${row().id}`}
                  accessibilityLabel={`${row().name}, ${row().port ? `port ${row().port}` : `PID ${row().pid}`}`}
                  disabled={!row().url}
                  onPress={() => p.open(row().id)}
                  class={`flex-1 min-w-0 h-full flex-row items-center gap-2 ${feedback}`}
                >
                  <Text class="flex-1 text-[12px] font-medium text-on-blackout line-clamp-1">
                    {row().name}
                  </Text>
                  <Text class="text-[11px] text-on-blackout/50 tabular-nums">
                    {row().port ? `:${row().port}` : `PID ${row().pid}`}
                  </Text>
                </Button>
                <If when={row().url}>
                  <IconButton
                    id={`open-${row().id}`}
                    icon="external-link"
                    label={`Open ${row().name}`}
                    size={12}
                    tone="on-blackout"
                    press={() => p.open(row().id)}
                    class="size-6 rounded-[6px] opacity-60 hover:opacity-100 hover:bg-on-blackout/10 focus-visible:bg-on-blackout/15"
                  />
                </If>
                <IconButton
                  id={`stop-${row().id}`}
                  icon="stop"
                  label={`Stop ${row().name}`}
                  size={11}
                  tone="on-blackout"
                  press={() => p.stop(row().id)}
                  class="size-6 rounded-[6px] opacity-60 hover:opacity-100 hover:bg-on-blackout/10 focus-visible:bg-on-blackout/15"
                />
              </View>
            )}
          </Each>
        </Scroll>
      </If>
    </View>
  );
}

function DragWrap(p: { paths: string[]; disabled?: boolean; class?: string; children: JSX.Element }) {
  if (typeof FileDragSource === "function") {
    return (
      <FileDragSource paths={p.paths} disabled={!!p.disabled} class={p.class}>
        {p.children}
      </FileDragSource>
    );
  }
  return <View class={p.class}>{p.children}</View>;
}

function ShelfTile(p: {
  files: () => FileRef[] | undefined;
  dragOver: boolean;
  reveal: (path: string) => void;
  remove: (id: number) => void;
  copyOne: (id: number) => void;
  copyPath: (path: string) => void;
  dragAll: (files: FileRef[]) => void;
  clearAll: (files: FileRef[]) => void;
  perform: (action: Promise<unknown>) => void;
}) {
  const list = () => p.files() ?? [];
  const count = () => list().length;
  const availablePaths = () => list().filter(f => f.available).map(f => f.path);

  function fileMenu(file: FileRef, at?: { x: number; y: number }) {
    const { id, path, available } = file;
    p.perform(
      Menu.popup(
        [
          { label: "Copy File", disabled: !available, onSelect: () => p.copyOne(id) },
          { label: "Copy Path", onSelect: () => p.copyPath(path) },
          { label: "Show in Finder", disabled: !available, onSelect: () => p.reveal(path) },
          { type: "separator" },
          { label: "Remove from Shelf", onSelect: () => p.remove(id) },
        ],
        at,
      ),
    );
  }

  function stackMenu(at?: { x: number; y: number }) {
    const files = list();
    const available = files.filter(f => f.available);
    p.perform(
      Menu.popup(
        [
          {
            label: `Copy All (${available.length || files.length})`,
            disabled: files.length === 0,
            onSelect: () => p.dragAll(files),
          },
          {
            label: "Show First in Finder",
            disabled: available.length === 0,
            onSelect: () => { if (available[0]) p.reveal(available[0].path); },
          },
          { type: "separator" },
          {
            label: "Clear Shelf",
            disabled: files.length === 0,
            onSelect: () => p.clearAll(files),
          },
        ],
        at,
      ),
    );
  }

  return (
    <View
      testID="island-tile-shelf"
      class={`flex-1 min-w-0 w-full rounded-[16px] border px-3.5 py-2.5 gap-2 ${
        p.dragOver ? "bg-primary-soft border-primary" : "bg-island-tile border-island-border"
      }`}
    >
      <Text class={tileHeading}>File Shelf</Text>
      <If
        when={count() > 0}
        else={
          <View class="h-8 flex-row items-center gap-2">
            <Icon name="folder" size={14} tone={p.dragOver ? "primary" : "on-blackout"} class={p.dragOver ? "" : "opacity-40"} />
            <Text class={`text-[12px] ${p.dragOver ? "text-primary font-medium" : "text-on-blackout/45"}`}>
              {p.dragOver ? "Drop files to shelf" : "Drop files on the notch"}
            </Text>
          </View>
        }
      >
        <View class="h-9 flex-row items-center gap-2.5">
          <Scroll
            horizontal
            scrollbar={false}
            testID="island-shelf-list"
            accessibilityLabel="Shelved files"
            class="flex-1 h-9"
            contentClass="flex-row items-center gap-2"
          >
            <Each of={list()} key={file => file.id}>
              {file => (
                <View
                  testID={`shelf-chip-${file().id}`}
                  class="h-8 max-w-[152px] flex-row items-center gap-1 pl-2.5 pr-1 rounded-[10px] bg-on-blackout/5 border border-island-border"
                  onContextMenu={e => fileMenu(file(), e.pagePosition)}
                >
                  <DragWrap
                    paths={file().available ? [file().path] : []}
                    disabled={!file().available}
                    class="h-full min-w-0"
                  >
                    <Button
                      testID={`shelf-${file().id}`}
                      accessibilityLabel={file().path}
                      disabled={!file().available}
                      onPress={() => p.reveal(file().path)}
                      class={`h-full flex-row items-center gap-1.5 min-w-0 ${feedback}`}
                    >
                      <Icon
                        name={fileIcon(file().name)}
                        size={13}
                        tone="on-blackout"
                        class={file().available ? "opacity-75" : "opacity-35"}
                      />
                      <Text
                        class={`text-[12px] ${file().available ? "text-on-blackout" : "text-on-blackout/45"}`}
                        style={{ numberOfLines: 1, textOverflow: "ellipsis-middle", maxWidth: 96 }}
                      >
                        {file().name}
                      </Text>
                    </Button>
                  </DragWrap>
                  <IconButton
                    id={`shelf-remove-${file().id}`}
                    icon="x"
                    label={`Remove ${file().name} from shelf`}
                    size={11}
                    tone="on-blackout"
                    press={() => p.remove(file().id)}
                    class="size-5 rounded-[5px] opacity-45 hover:opacity-100 hover:bg-on-blackout/10 focus-visible:bg-on-blackout/15"
                  />
                </View>
              )}
            </Each>
          </Scroll>
          <DragWrap paths={availablePaths()} disabled={availablePaths().length === 0} class="shrink-0">
            <Button
              testID="island-shelf-drag-all"
              accessibilityLabel={`Drag All (${count()})`}
              accessibilityHint="Drag out or click to copy all shelved files; right-click for stack actions"
              onPress={() => p.dragAll(list())}
              onContextMenu={e => stackMenu(e.pagePosition)}
              class="h-8 px-3 rounded-[10px] bg-primary-soft border border-primary-border flex-row items-center gap-1.5 shrink-0 hover:bg-primary/20 active:opacity-80 focus-visible:border-primary"
            >
              <Icon name="drag" size={13} tone="primary" />
              <Text class="text-[12px] font-medium text-primary tabular-nums">
                {`Drag All (${count()})`}
              </Text>
            </Button>
          </DragWrap>
        </View>
      </If>
    </View>
  );
}

// This subtree (and in particular the process scan) only lives while expanded.
export function Expanded(p: {
  revision: number;
  items: Activity[];
  message: string;
  usageEnabled: () => boolean;
  close: () => void;
  settings: () => void;
  providers: Provider[];
  hud?: JSX.Element;
  perform: (action: Promise<unknown>) => void;
  modules?: readonly string[];
  showAwake?: boolean;
  showAiLimits?: boolean;
  showServers?: boolean;
  showShelf?: boolean;
  limitWarning?: number;
  dragOver?: boolean;
  notchWidth?: number;
  topBarHeight?: number;
  onCopyStack?: (count: number) => void;
}) {
  const showAwake = () => p.showAwake !== false;
  const showAiLimits = () => p.showAiLimits !== false;
  const showServers = () => p.showServers !== false;
  const showShelf = () => p.showShelf !== false;

  const servers = resource(showServers, active =>
    active ? (Bip.request({ method: "servers.list" }) as Promise<Server[]>) : Promise.resolve([]),
  );
  poll(servers, 3000, showServers);

  const shelf = resource(
    () => (showShelf() ? p.revision : false),
    () => Bip.request({ method: "shelf.list" }) as Promise<FileRef[]>,
  );

  const transientItems = computed(() => p.items.filter(item => !item.agent));
  const rows = computed(() =>
    layoutRows(p.modules ?? DEFAULT_MODULES, {
      ai_limits: showAiLimits(),
      servers: showServers(),
      shelf: showShelf(),
    }),
  );

  const powerBusy = signal(false);
  let disposed = false;
  cleanup(() => { disposed = true; });

  function sendPower(action: string, value?: string) {
    if (powerBusy()) return;
    powerBusy.set(true);
    p.perform(runPower(action, value).finally(() => { if (!disposed) powerBusy.set(false); }));
  }

  const openSettings = () => { p.close(); p.settings(); };
  keymap.bind({ escape: p.close, "mod+,": openSettings }, { when: "always" });

  function launch(id: string | null) {
    if (id && Bip.find(id)?.kind === "Application") p.perform(Bip.perform(id, "", "open", false, false, []));
  }

  function stopServer(id: string, force = false) {
    p.perform(Bip.request({ method: "servers.stop", id, force }));
  }

  function dragAllFiles(files: FileRef[]) {
    if (!files.length) return;
    const available = files.filter(f => f.available);
    if (available.length === 1) {
      p.perform(
        Bip.request({ method: "shelf.copy", id: available[0].id }).then(() => {
          p.onCopyStack?.(1);
        }),
      );
      return;
    }
    const paths = (available.length ? available : files).map(f => f.path).join("\n");
    p.perform(
      Bip.write(paths, false).then(() => {
        p.onCopyStack?.(available.length || files.length);
      }),
    );
  }

  function clearShelf(files: FileRef[]) {
    p.perform(Promise.all(files.map(f => Bip.request({ method: "shelf.remove", id: f.id }))));
  }

  function renderTile(id: IslandModuleId) {
    switch (id) {
      case "ai_limits":
        return (
          <AiLimitsTile
            providers={p.providers}
            usageEnabled={p.usageEnabled}
            limitWarning={p.limitWarning ?? 80}
            settings={openSettings}
            perform={p.perform}
          />
        );
      case "servers":
        return (
          <ServersTile
            servers={servers}
            loading={servers.loading}
            error={servers.error}
            open={serverId => p.perform(Bip.request({ method: "servers.open", id: serverId }))}
            copyUrl={url => p.perform(Bip.write(url, false))}
            stop={stopServer}
            perform={p.perform}
          />
        );
      case "shelf":
        return (
          <ShelfTile
            files={shelf}
            dragOver={!!p.dragOver}
            reveal={path => p.perform(revealPath(path))}
            remove={fileId => p.perform(Bip.request({ method: "shelf.remove", id: fileId }))}
            copyOne={fileId => p.perform(Bip.request({ method: "shelf.copy", id: fileId }))}
            copyPath={path => p.perform(Bip.write(path, false))}
            dragAll={dragAllFiles}
            clearAll={clearShelf}
            perform={p.perform}
          />
        );
    }
  }

  return (
    <View testID="island-content" accessibilityLabel="Dynamic Island" class="px-4 pb-4 gap-3">
      <View
        testID="island-top-bar"
        class="flex-row items-center justify-between gap-2"
        style={{ height: Math.max(32, p.topBarHeight ?? 32) }}
      >
        <View class="flex-1 flex-row items-center gap-2 min-w-0">
          <If when={transientItems().length > 0}>
            <Each of={transientItems().slice(0, 1)} key={item => item.id}>
              {item => (
                <Button
                  testID={`island-activity-${item().id}`}
                  accessibilityLabel={`${item().title}, ${activityStatus(item())}`}
                  disabled={!item().when || Bip.find(item().when!)?.kind !== "Application"}
                  onPress={() => launch(item().when)}
                  class={`h-6 px-2 rounded-[7px] flex-row items-center gap-1.5 max-w-full ${feedback}`}
                >
                  <Text class="text-[12px] font-medium text-on-blackout line-clamp-1">{item().title}</Text>
                  <Text class="text-[11px] text-on-blackout/55 tabular-nums">{activityStatus(item())}</Text>
                </Button>
              )}
            </Each>
          </If>
        </View>
        <If when={(p.notchWidth ?? 0) > 0}>
          <View style={{ width: p.notchWidth }} />
        </If>
        <View class="flex-1 flex-row items-center justify-end gap-2 min-w-0">
          <If when={showAwake() && power().active}>
            <Button
              testID="island-keep-awake-toggle"
              accessibilityLabel={`Awake ${power().label}`}
              accessibilityHint={
                power().remaining !== null
                  ? "Click to stop Keep Awake, right-click to extend"
                  : "Click to stop Keep Awake"
              }
              disabled={powerBusy()}
              onPress={() => sendPower("stop")}
              onContextMenu={e => {
                const items = [];
                if (power().remaining !== null) {
                  items.push({ label: "Extend +30m", onSelect: () => sendPower("extend", "30m") });
                }
                items.push({ label: "Stop Keep Awake", onSelect: () => sendPower("stop") });
                p.perform(Menu.popup(items, e.pagePosition));
              }}
              class="h-6 px-2 rounded-[7px] items-center justify-center hover:bg-primary-soft focus-visible:bg-primary-soft disabled:opacity-50"
            >
              <Text class="text-[12px] font-medium text-primary tabular-nums line-clamp-1">
                {power().paused ? "Awake · Paused" : `Awake · ${power().label}`}
              </Text>
            </Button>
          </If>
          <IconButton
            id="island-settings"
            icon="gear"
            label="Island settings"
            size={14}
            tone="on-blackout"
            press={openSettings}
            class="size-6 rounded-[7px] opacity-65 hover:opacity-100 hover:bg-island-tile focus-visible:bg-island-tile"
          />
        </View>
      </View>

      {p.hud}

      <Each of={rows()} key={row => row.join("+")}>
        {row => (
          <View
            testID={`island-row-${row().join("-")}`}
            class={row().length > 1 ? "flex-row gap-3" : "flex-row w-full"}
          >
            <Each of={row()} key={id => id}>{id => renderTile(id())}</Each>
          </View>
        )}
      </Each>

      <If when={rows().length === 0 && (profile()?.values.island?.widgets ?? []).length === 0}>
        <Button
          testID="island-empty-modules"
          accessibilityLabel="No modules enabled, open Island settings"
          onPress={openSettings}
          class={`h-11 w-full rounded-[14px] bg-island-tile border border-island-border items-center justify-center hover:bg-on-blackout/10 ${feedback}`}
        >
          <Text class="text-[12px] text-on-blackout/55">No modules enabled · Open Settings</Text>
        </Button>
      </If>

      <If when={(profile()?.values.island?.widgets ?? []).length > 0}>
        <View class="gap-2">
          <Each of={profile()?.values.island?.widgets ?? []}>
            {id => (
              <View class="h-14 rounded-[14px] bg-island-tile border border-island-border overflow-hidden">
                <ExtensionSurface command={`island:${id()}`} class="flex-1" />
              </View>
            )}
          </Each>
        </View>
      </If>

      <If when={String(p.message || servers.error() || shelf.error() || "")}>
        {error => <Text class={warningText}>{error()}</Text>}
      </If>
    </View>
  );
}
