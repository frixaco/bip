import { Scroll, Text, View, cleanup, computed, keymap, resource, signal, type AnimatedValue, type JSX } from "nsh";
import { Button } from "nsh/base";
import { Menu, revealPath } from "nsh/desktop";
import { Bip, ExtensionSurface, FileDragSource } from "bip-native";
import { ServerStopButton, type ServerRow } from "../features/servers";
import { poll } from "../state/media";
import { power, runPower } from "../state/power";
import { capabilities, extensionWidgets } from "../state/profile";
import { Icon, IconButton, type IconName } from "../ui";
import { islandGlass } from "../ui/glass";
import { islandWidth } from "../ui/tokens";

export type Activity = {
  id: string;
  title: string;
  progress: number | null;
  when: string | null;
  finished: boolean;
  agent?: "working" | "waiting" | "finished";
};
export type IslandTileSpec = { id: string; size: "half" | "full" };

type FileRef = { id: number; name: string; path: string; available: boolean };

export const DEFAULT_MODULES = ["ai-usage/limits", "servers", "shelf"] as const;
export const feedback = "focus-visible:bg-on-blackout/15 active:opacity-75";
export const label = "text-on-blackout text-[12px] line-clamp-1";
const tileSurface = "bg-island-tile border border-island-border rounded-[16px]";
const tileHeading = "text-[11px] font-medium text-on-blackout/65 line-clamp-1";
const warningText = "text-destructive text-[12px] line-clamp-2";

const IMAGE_EXTENSIONS = new Set(["png", "jpg", "jpeg", "webp", "gif", "svg", "heic", "heif", "avif", "bmp"]);

export function activityStatus(item: Activity) {
  if (item.agent === "waiting") return "Needs approval";
  if (item.agent === "working") return "Working";
  if (item.finished) return "Done";
  return item.progress === null ? "Active" : `${Math.round(100 * item.progress)}%`;
}

function fileIcon(name: string): IconName {
  const dot = name.lastIndexOf(".");
  if (dot > 0 && IMAGE_EXTENSIONS.has(name.slice(dot + 1).toLowerCase())) return "image";
  return "file";
}

function extensionTileSize(
  extensions: ReadonlyMap<string, "half" | "full"> | readonly string[] | undefined,
  id: string,
): "half" | "full" | undefined {
  if (!extensions) return undefined;
  if (Array.isArray(extensions)) {
    return extensions.includes(id) ? "half" : undefined;
  }
  const size = (extensions as ReadonlyMap<string, "half" | "full">).get(id);
  return size === undefined ? undefined : size === "full" ? "full" : "half";
}

export function layoutRows(
  modules: readonly string[],
  visible: {
    servers: boolean;
    shelf: boolean;
    extensions?: ReadonlyMap<string, "half" | "full"> | readonly string[];
  },
): string[][] {
  const seen = new Set<string>();
  const active: IslandTileSpec[] = [];
  for (const id of modules) {
    if (seen.has(id)) continue;
    if (id === "servers") {
      if (!visible.servers) continue;
      seen.add(id);
      active.push({ id, size: "half" });
    } else if (id === "shelf") {
      if (!visible.shelf) continue;
      seen.add(id);
      active.push({ id, size: "full" });
    } else if (id.includes("/")) {
      const size = extensionTileSize(visible.extensions, id);
      if (!size) continue;
      seen.add(id);
      active.push({ id, size });
    }
  }
  const rows: string[][] = [];
  let lastHalf = false;
  for (const tile of active) {
    const last = rows[rows.length - 1];
    if (tile.size === "half" && last && last.length === 1 && lastHalf) {
      last.push(tile.id);
      lastHalf = false;
    } else {
      rows.push([tile.id]);
      lastHalf = tile.size === "half";
    }
  }
  return rows;
}

function ServersTile(p: {
  servers: () => ServerRow[] | undefined;
  loading: () => boolean;
  error: () => unknown;
  open: (id: string) => void;
  copyUrl: (url: string) => void;
  stop: (id: string, force?: boolean) => void;
  perform: (action: Promise<unknown>) => void;
}) {
  const count = () => p.servers()?.length ?? 0;
  return (
    <View testID="island-tile-servers" role="region" accessibilityLabel="Servers tile" class={`flex-1 min-w-0 h-[164px] gap-2 py-3.5 overflow-hidden ${tileSurface}`}>
      <View class="flex-row items-center justify-between gap-2 mx-3.5">
        <Text class={tileHeading}>Servers</Text>
        <If when={count() > 3}>
          <Text testID="island-servers-count" class="text-[11px] text-on-blackout/65 tabular-nums">
            {`${count()} total`}
          </Text>
        </If>
      </View>
      <If
        when={count() > 0}
        else={
          <View class="flex-1 items-center justify-center">
            <Text class="text-[12px] text-on-blackout/65">
              {p.loading() ? "Checking…" : p.error() ? "Unavailable" : "No servers running"}
            </Text>
          </View>
        }
      >
        <Scroll
          testID="island-servers-list"
          accessibilityLabel="Dev servers"
          fadingEdgeLength={6}
          class="flex-1 mx-3.5"
          contentClass="gap-1.5"
        >
          <Each of={p.servers()} key={row => row.id}>
            {row => (
              <View
                testID={`island-server-row-${row().id}`}
                class="h-8 rounded-[9px] bg-on-blackout/5 flex-row items-center gap-1 pr-1"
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
                  accessibilityLabel={`${row().url ? "Open " : ""}${row().name}, ${row().port ? `port ${row().port}` : `PID ${row().pid}`}`}
                  disabled={!row().url}
                  onPress={() => p.open(row().id)}
                  class={`flex-1 min-w-0 h-full flex-row items-center gap-2 pl-2.5 pr-1 rounded-[9px] hover:bg-on-blackout/5 disabled:bg-transparent ${feedback}`}
                >
                  <Text class="flex-1 text-[12px] font-medium text-on-blackout line-clamp-1">
                    {row().name}
                  </Text>
                  <Text class="text-[11px] text-on-blackout/65 font-mono tabular-nums">
                    {row().port ? `:${row().port}` : `PID ${row().pid}`}
                  </Text>
                  <View class="size-3">
                    <If when={row().url}>
                      <Icon name="external-link" size={12} tone="on-blackout" class="opacity-70" />
                    </If>
                  </View>
                </Button>
                <ServerStopButton island row={row()} press={() => p.stop(row().id)} />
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
  const availablePaths = computed(() => list().filter(f => f.available).map(f => f.path));
  const copyLabel = () => availablePaths().length === 1 ? "Copy File"
    : count() === 1 ? "Copy Path" : `Copy Paths (${availablePaths().length || count()})`;
  const stackLabel = () => {
    const available = availablePaths().length;
    if (!available) return copyLabel();
    return available === count() ? `Drag All (${available})` : `Drag (${available})`;
  };

  function fileMenu(file: FileRef, at?: { x: number; y: number }) {
    const { id, path, available } = file;
    p.perform(
      Menu.popup(
        [
          { label: "Copy File", disabled: !available, onSelect: () => p.copyOne(id) },
          { label: "Copy Path", onSelect: () => p.copyPath(path) },
          { label: `Show in ${capabilities().fileManagerName}`, disabled: !available, onSelect: () => p.reveal(path) },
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
            label: copyLabel(),
            disabled: files.length === 0,
            onSelect: () => p.dragAll(files),
          },
          {
            label: `Show First in ${capabilities().fileManagerName}`,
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
      role="region"
      accessibilityLabel="File shelf tile"
      class={`flex-1 min-w-0 w-full rounded-[16px] border px-3.5 py-2.5 gap-2 ${
        p.dragOver ? "bg-primary-soft border-primary" : "bg-island-tile border-island-border"
      }`}
    >
      <Text class={tileHeading}>File Shelf</Text>
      <If
        when={count() > 0}
        else={
          <View class="h-9 flex-row items-center gap-2">
            <Icon name="folder" size={14} tone={p.dragOver ? "primary" : "on-blackout"} class={p.dragOver ? "" : "opacity-65"} />
            <Text class={`text-[12px] ${p.dragOver ? "text-primary font-medium" : "text-on-blackout/65"}`}>
              Drop files here
            </Text>
          </View>
        }
      >
        <View class="h-9 flex-row items-center gap-2.5">
          <Scroll
            horizontal
            scrollbar={false}
            fadingEdgeLength={16}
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
                      accessibilityLabel={file().available ? file().path : `${file().path}, unavailable`}
                      disabled={!file().available}
                      onPress={() => p.reveal(file().path)}
                      class={`h-full flex-row items-center gap-1.5 min-w-0 rounded-[6px] hover:bg-on-blackout/5 disabled:bg-transparent ${feedback}`}
                    >
                      <Icon
                        name={file().available ? fileIcon(file().name) : "alert"}
                        size={13}
                        tone="on-blackout"
                        class={file().available ? "opacity-75" : "opacity-60"}
                      />
                      <Text
                        class={`text-[12px] ${file().available ? "text-on-blackout" : "text-on-blackout/60"}`}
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
                    class="size-5 rounded-[5px] opacity-65 hover:opacity-100 hover:bg-on-blackout/10 focus-visible:bg-on-blackout/15"
                  />
                </View>
              )}
            </Each>
          </Scroll>
          <DragWrap paths={availablePaths()} disabled={availablePaths().length === 0} class="shrink-0">
            <Button
              testID="island-shelf-drag-all"
              accessibilityLabel={stackLabel()}
              accessibilityHint={availablePaths().length
                ? `Drag files out or click to ${copyLabel().toLowerCase()}. Right-click for shelf actions.`
                : "Files unavailable. Right-click for shelf actions."}
              onPress={() => p.dragAll(list())}
              onContextMenu={e => stackMenu(e.pagePosition)}
              style={islandGlass()}
              class={`h-8 px-3.5 rounded-full flex-row items-center gap-1.5 shrink-0 bg-island-tile hover:bg-on-blackout/10 ${feedback}`}
            >
              <Icon name={availablePaths().length ? "drag" : "copy"} size={14} tone="on-blackout" />
              <Text class="text-[12px] font-medium text-on-blackout tabular-nums">
                {stackLabel()}
              </Text>
            </Button>
          </DragWrap>
        </View>
      </If>
    </View>
  );
}

// This subtree (and in particular the process scan) unmounts when the island finishes closing.
export function Expanded(p: {
  progress: AnimatedValue;
  handle: { width: number; height: number };
  closing: boolean;
  revision: number;
  items: Activity[];
  message: string;
  close: () => void;
  settings: () => void;
  hud?: JSX.Element;
  perform: (action: Promise<unknown>) => void;
  modules?: readonly string[];
  showAwake?: boolean;
  showServers?: boolean;
  showShelf?: boolean;
  dragOver?: boolean;
  notchWidth?: number;
  topBarHeight?: number;
  maxHeight: number;
  onCopyStack?: (detail: string) => void;
}) {
  // The island closes to the handle's width, but the space below it closes to zero.
  const widthScale = computed(() => p.progress.interpolate({
    inputRange: [0, 1], outputRange: [p.handle.width / islandWidth, 1],
  }));
  const showAwake = () => p.showAwake !== false;
  const showServers = () => p.showServers !== false;
  const showShelf = () => p.showShelf !== false;

  const servers = resource(showServers, active =>
    active ? (Bip.request({ method: "servers.list" }) as Promise<ServerRow[]>) : Promise.resolve([]),
  );
  poll(servers, 3000, showServers);

  const shelf = resource(
    () => (showShelf() ? p.revision : false),
    () => Bip.request({ method: "shelf.list" }) as Promise<FileRef[]>,
  );

  const transientItems = computed(() => p.items);
  const extSizes = computed(() => {
    const map = new Map<string, "half" | "full">();
    for (const w of extensionWidgets("island")) {
      map.set(w.id, w.islandSize);
    }
    return map;
  });
  const rows = computed(() =>
    layoutRows(p.modules ?? DEFAULT_MODULES, {
      servers: showServers(),
      shelf: showShelf(),
      extensions: extSizes(),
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
          p.onCopyStack?.("1 file");
        }),
      );
      return;
    }
    const paths = (available.length ? available : files).map(f => f.path);
    p.perform(
      Bip.write(paths.join("\n"), false).then(() => {
        p.onCopyStack?.(paths.length === 1 ? "1 path" : `${paths.length} paths`);
      }),
    );
  }

  function clearShelf(files: FileRef[]) {
    p.perform(Promise.all(files.map(f => Bip.request({ method: "shelf.remove", id: f.id }))));
  }

  function renderTile(id: string) {
    if (id === "servers") {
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
    }
    if (id === "shelf") {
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
    const size = extSizes().get(id) ?? "half";
    if (size === "full") {
      return (
        <View testID={`island-tile-${id}`} role="region" accessibilityLabel={`${id} tile`} class={`flex-1 min-w-0 w-full min-h-[76px] overflow-hidden ${tileSurface}`}>
          <ExtensionSurface command={`island:${id}`} class="flex-1" />
        </View>
      );
    }
    return (
      <View testID={`island-tile-${id}`} role="region" accessibilityLabel={`${id} tile`} class={`flex-1 min-w-0 h-[164px] overflow-hidden ${tileSurface}`}>
        <ExtensionSurface command={`island:${id}`} class="flex-1" />
      </View>
    );
  }

  return (
    <View
      testID="island-content"
      role="region"
      accessibilityLabel="Dynamic Island expanded"
      class="shrink-0 px-4 pb-4 gap-3"
      style={{
        width: islandWidth - 2,
        maxHeight: p.maxHeight,
        scale: [widthScale(), p.progress],
        transformOrigin: [0, p.handle.height],
        pointerEvents: p.closing ? "none" : "auto",
      }}
    >
      <View
        testID="island-top-bar"
        role="region"
        accessibilityLabel="Dynamic Island top bar"
        class="shrink-0 flex-row items-center justify-between gap-2"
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
                  style={islandGlass()}
                  class={`h-7 px-3 rounded-full flex-row items-center gap-1.5 shrink min-w-0 bg-island-tile hover:bg-on-blackout/10 disabled:bg-island-tile ${feedback}`}
                >
                  <Text class="shrink min-w-0 text-[12px] font-medium text-on-blackout line-clamp-1">{item().title}</Text>
                  <Text class="shrink-0 text-[11px] text-on-blackout/65 tabular-nums">{activityStatus(item())}</Text>
                </Button>
              )}
            </Each>
          </If>
        </View>
        <If when={(p.notchWidth ?? 0) > 0}>
          <View class="shrink-0" style={{ width: p.notchWidth }} />
        </If>
        <View class="flex-1 flex-row items-center justify-end min-w-0">
          <View style={islandGlass()} class="shrink min-w-0 flex-row items-center rounded-full bg-island-tile">
            <If when={showAwake() && power().active}>
              <Button
                testID="island-keep-awake-toggle"
                accessibilityLabel={`Awake ${power().paused ? "Paused" : power().label}`}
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
                class="h-7 pl-3 pr-2 shrink min-w-0 rounded-full items-center justify-center hover:bg-primary-soft focus-visible:bg-primary-soft active:opacity-75 disabled:opacity-50"
              >
                <Text class="text-[12px] font-medium text-island-primary tabular-nums line-clamp-1">
                  {power().paused ? "Awake · Paused" : `Awake · ${power().label}`}
                </Text>
              </Button>
            </If>
            <IconButton
              id="island-settings"
              icon="gear"
              label="Island settings"
              tooltipPlacement="left"
              size={16}
              tone="on-blackout"
              press={openSettings}
              class="shrink-0 rounded-full opacity-80 hover:opacity-100 hover:bg-on-blackout/10 focus-visible:bg-on-blackout/15"
            />
          </View>
        </View>
      </View>

      {p.hud}

      <If when={rows().length > 0}>
        <Scroll accessibilityLabel="Island tiles" class="shrink min-h-0" contentClass="gap-3" fadingEdgeLength={12}>
          <Each of={rows()} key={row => row.join("+")}>
            {row => (
              <View testID={`island-row-${row().join("-")}`} class="shrink-0 flex-row gap-3 w-full">
                <Each of={row()} key={id => id}>{id => renderTile(id())}</Each>
              </View>
            )}
          </Each>
        </Scroll>
      </If>

      <If when={rows().length === 0}>
        <Button
          testID="island-empty-modules"
          accessibilityLabel="No tiles enabled, open Island settings"
          onPress={openSettings}
          class={`h-11 w-full rounded-[14px] bg-island-tile border border-island-border items-center justify-center hover:bg-on-blackout/10 ${feedback}`}
        >
          <Text class="text-[12px] text-on-blackout/80">No tiles enabled · Open Settings</Text>
        </Button>
      </If>

      <If when={String(p.message || servers.error() || shelf.error() || "")}>
        {error => <Text class={warningText}>{error()}</Text>}
      </If>
    </View>
  );
}
