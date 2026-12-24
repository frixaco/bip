import { Image, Text, View, keymap, resource, signal, token, type JSX } from "nsh";
import { Button, Command, Tooltip, type Align, type CommandProps, type CommandRef, type Placement } from "nsh/base";
import { actionRow, compactRow, glass, row, searchBar, searchText } from "./tokens";

export type { CommandRef };

export function Hint(p: { text: string; disabled?: boolean; align?: Align; placement?: Placement }) {
  return <Tooltip align={p.align ?? "center"} placement={p.placement ?? "top"} disabled={!!p.disabled}
    class="max-w-96 rounded-lg bg-popover px-2.5 py-1.5 shadow-md">
    <Text class="text-[12px] text-foreground">{p.text}</Text>
  </Tooltip>;
}

const paths: Record<string, string> = {
  search: "M17 17l5 5M19 11a8 8 0 1 1-16 0 8 8 0 1 1 16 0",
  clear: "M6 6l12 12M6 18 18 6",
  history: "M3 11a9 9 0 1 1 2 7M3 5v6h6M12 7v5l4 2",
  paste: "M9 5H5v16h14V5h-4M9 3h6v4H9zM9 12h6M9 16h4",
  swap: "M3 8h18l-5-5M21 16H3l5 5",
  link: "M9 15l6-6M7 12l-2 2a4 4 0 0 0 6 6l3-3M17 12l2-2a4 4 0 0 0-6-6l-3 3",
  edit: "M5 15 17 3l4 4L9 19l-5 1zM14 6l4 4",
  hide: "M3 3l18 18M9 5c5-1 10 2 13 7l-3 4M6 7l-4 5q6 9 14 6",
  contents: "M3 7l9-4 9 4v10l-9 4-9-4zM3 7l9 4 9-4M12 11v10",
  open: "M7 17 18 6M8 6h10v10",
  reveal: "M3 19V5h7l2 3h9v11z",
  "open-with": "M14 3h7v7m0-7-10 10m-1-8H4v15h15v-6",
  "quick-look": "M2 12Q12-3 22 12Q12 27 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
  info: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 8v.1M11 12h1v5h1",
  name: "M3 8V5h18v3M12 5v14M9 19h6",
  path: "M3 5h5v5H3zM16 14h5v5h-5zM8 7h4v10h4",
  share: "M5 10H3v11h18V10h-2M12 15V2M7 7l5-5 5 5",
  trash: "M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7M14 10v7",
  larger: "M12 4v16M4 12h16",
  play: "M6 4l13 8-13 8z",
  pause: "M7 4h2v16H7zM15 4h2v16h-2z",
  previous: "M5 4v16M19 4 7 12l12 8z",
  next: "M19 4v16M5 4l12 8-12 8z",
  refresh: "M20 4v6h-6M20 10a8 8 0 1 0 0 5",
  "show-widgets": "M3 4h7v7H3zM14 4h7v7h-7zM3 15h7v5H3zM14 15h7v5h-7z",
  "hide-widgets": "M3 3l18 18M9 4h12v12M15 20H3V8",
  smaller: "M4 12h16",
  left: "M21 12H3m8-8-8 8 8 8",
  right: "M3 12h18m-8-8 8 8-8 8",
  favorite: "M12 2l3 6.5 7 1-5 5 1 7-6-3-6 3 1-7-5-5 7-1z",
  unfavorite: "M5 12h14",
  copy: "M8 8h12v13H8zM4 16V3h11",
  use: "M4 12h15m-6-6 6 6-6 6",
  globe: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M2 12h20M12 2C6 7 6 17 12 22 18 17 18 7 12 2",
  calc: "M5 9h14M5 15h14",
  translate: "M2 5h12M8 2v3M5 8c1 3 3 5 6 7M12 5c-1 5-5 10-9 12M12 21l5-12 5 12M14 17h6",
  error: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 7v6M12 17v.1",
  quit: "M12 2v8M6 5a9 9 0 1 0 12 0",
  command: "M8 8H5a3 3 0 1 1 3-3v14a3 3 0 1 1-3-3h14a3 3 0 1 1-3 3V5a3 3 0 1 1 3 3H8",
  script: "M3 6l6 6-6 6m9 0h9",
  settings: "M3 7h6m4 0h8M3 17h11m4 0h3M13 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0m5 10a2 2 0 1 1-4 0 2 2 0 1 1 4 0",
  file: "M6 2h8l5 5v15H6zM14 2v6h5",
};

const filledPaths: Record<string, string> = {
  limits: "M3 12h4v9H3zM10 3h4v18h-4zM17 8h4v13h-4z",
  music: "M8 5l12-3v14a4 3 0 1 1-2-2.6V7l-8 2v10a4 3 0 1 1-2-2.6z",
  previous: "M4 4h3v16H4zM20 4v16L7 12z",
  play: "M6 3v18l15-9z",
  pause: "M5 4h5v16H5zM14 4h5v16h-5z",
  next: "M17 4h3v16h-3zM4 4v16l13-8z",
};

const svgCache = new Map<string, string>();
function iconUri(name: string, filled: boolean) {
  const key = filled ? `f:${name}` : name;
  let uri = svgCache.get(key);
  if (!uri) {
    const svg = filled
      ? `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="${filledPaths[name] ?? paths[name] ?? paths.command}"/></svg>`
      : `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="2"><path d="${paths[name] ?? paths.command}"/></svg>`;
    uri = `data:image/svg+xml,${encodeURIComponent(svg)}`;
    svgCache.set(key, uri);
  }
  return uri;
}

const actionIcons: Record<string,string> = {
  "quit-app": "quit", "force-quit": "quit", "restart-app": "refresh", "delete-link": "trash",
  "edit-link": "edit", "duplicate-link": "copy", "save-link": "link", deeplink: "link", uninstall: "trash",
  "copy-file": "copy", "paste-file": "paste", run: "play", terminal: "script", rates: "refresh", assign: "command",
  unformatted: "copy", equation: "calc", duplicate: "copy", forget: "history", exclude: "hide", view: "open",
};
const destructive = new Set(["trash", "uninstall", "force-quit", "delete-link", "delete", "delete-all"]);

export function Icon(p: { name: string; size: number; accent?: boolean; filled?: boolean }) {
  return <Image src={iconUri(p.name, !!p.filled)}
    style={{ width: p.size, height: p.size, tintColor: token(p.accent ? "primary" : p.filled ? "foreground" : "muted-foreground") }} />;
}

export function BackButton(p: { id: string; back: () => void }) {
  return <Button testID={p.id} accessibilityLabel="Back" onPress={p.back}
    class="size-8 items-center justify-center rounded-lg hover:bg-keycap focus-visible:bg-accent">
    <Text class="text-xl text-muted-foreground">←</Text>
  </Button>;
}

function ItemIcon(p: { id: string; kind: string; loadIcon?: (id: string) => Promise<string | null> }) {
  const image = resource(
    () => (p.loadIcon && (p.kind === "Application" || p.kind === "System Settings") ? p.id : null),
    id => p.loadIcon!(id),
  );
  const fallback = () => p.kind === "Quicklink" ? "globe" : p.id in paths ? p.id :
    p.kind === "File" ? "file" : p.kind === "Folder" ? "reveal" : p.kind === "Script" ? "script" :
    p.kind === "System Action" || p.id === "bip.settings" ? "settings" : "command";
  return (
    <View class="size-[30px] items-center justify-center">
      <If when={image.state() === "ready" ? image() : null} else={<Icon name={fallback()} size={22} accent />}>
        {src => <Image src={src()} class="size-[30px]" />}
      </If>
    </View>
  );
}

function Keys(p: { label: string }) {
  return <View class="min-w-[22px] h-5 px-1.5 items-center justify-center rounded-[5px] bg-keycap">
    <Text class="text-[12px] font-medium text-muted-foreground">{p.label}</Text>
  </View>;
}

export function Surface(p: { children: JSX.Element }) {
  return <View class="flex-1 overflow-hidden bg-veil" style={glass}>{p.children}</View>;
}

export function Results(p: CommandProps & { loadIcon?: (id: string) => Promise<string | null> }) {
  return <Command {...p} autoFocus filterable={false} separator={false}
    testID="palette" accessibilityLabel="Bip results" searchAccessibilityLabel={p.placeholder} class="flex-1"
    searchPrefix={p.searchPrefix ?? <Icon name="search" size={21} />}
    searchBarClass={searchBar} searchClass={searchText}
    listClass="flex-1 px-[9px] pb-2" itemClass={p.itemClass ?? (!p.query ? compactRow : row)}
    groupClass="h-[32px] justify-center px-3 text-[12px] font-medium text-muted-foreground"
    empty={p.empty ?? <View class="absolute inset-x-0 top-[136px] items-center gap-3">
      <Icon name="search" size={26} /><Text class="text-[15px] text-muted-foreground">No results</Text>
    </View>}
    renderItem={entry => (
      <View class="flex-1 flex-row items-center gap-3">
        <ItemIcon id={entry.id === "translating" ? "translate" : entry.id} kind={entry.keywords[0]} loadIcon={p.loadIcon} />
        <If when={entry.group === "Files"} else={
          <Text tooltip={<Hint text={entry.label} />} style={{ numberOfLines: 1 }} class={entry.id === "calc" || entry.id === "translate" ? "flex-1 text-[20px] font-semibold text-foreground" : "flex-1 text-[15px] font-medium text-foreground"}>{entry.label}</Text>
        }>
          <View class="flex-1" tooltip={<Hint align="start" text={entry.keywords[2]} />}>
            <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="text-[15px] font-medium text-foreground">{entry.label}</Text>
            <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="text-[12px] text-muted-foreground">{entry.keywords[1]}</Text>
          </View>
        </If>
        <If when={entry.keywords[0] === "Application" && entry.keywords[1] === "Running"}>
          <View class="size-[6px] rounded-full bg-primary" accessibilityLabel="Running" />
        </If>
        <If when={entry.checked}><Icon name="favorite" size={14} /></If>
        <If when={entry.group !== "Suggestions" && entry.group !== "Favorites" && entry.group !== "Files"}>
          <Text class="max-w-[200px] line-clamp-1 text-[13px] text-muted-foreground">{entry.keywords[0]}</Text>
        </If>
      </View>
    )} />;
}

export function Footer(p: { primary?: string; onRun: () => void; onActions: () => void; message: string }) {
  return (
    <View class="h-[46px] px-[15px] flex-row items-center border-t border-border">
      <View class="h-full flex-1 flex-row items-center gap-2 pl-1" desktop={{windowDrag:true}}>
        <View class="h-[16px] flex-row items-center gap-[2px]">
          <Each of={[8, 16, 12, 6]}>{h => <View class="w-[3px] rounded-full bg-primary" style={{height: h()}} />}</Each>
        </View>
        <Text tooltip={p.message ? <Hint align="start" text={p.message} /> : undefined} class="flex-1 line-clamp-1 text-[13px] text-muted-foreground font-medium">{p.message || "Bip"}</Text>
      </View>
      <If when={p.primary}>
        <Button onPress={p.onRun} testID="primary" accessibilityLabel={p.primary} class="h-8 flex-row gap-2 items-center px-2 rounded-lg hover:bg-keycap focus-visible:bg-accent">
          <Text class="text-[13px] font-medium text-foreground">{p.primary}</Text><Keys label="↵" />
        </Button>
        <View class="h-[15px] w-px bg-border mx-1" />
        <Button onPress={p.onActions} testID="actions" accessibilityLabel="Actions" class="h-8 flex-row items-center gap-2 px-2 rounded-lg hover:bg-keycap focus-visible:bg-accent">
          <Text class="text-[13px] text-muted-foreground">Actions</Text><Keys label={keymap.label("mod+k")} />
        </Button>
      </If>
    </View>
  );
}

export function ClearSearch(p: { clear: () => void }) {
  return <Button testID="clear-search" accessibilityLabel="Clear search" tooltip={<Hint placement="left" text="Clear search (Esc)" />} onPress={p.clear}
    class="size-7 items-center justify-center rounded-full hover:bg-keycap focus-visible:bg-accent active:bg-accent">
    <Icon name="clear" size={16} />
  </Button>;
}

export function ActionPanel(p: { items: CommandProps["items"]; close: () => void; run: (id: string) => void; apps?: boolean }) {
  let field: CommandRef | undefined;
  const query = signal("");
  const search = p.apps ? "Search applications" : "Search actions";
  return <View class="absolute inset-0">
    <Button testID="dismiss" accessibilityLabel="Dismiss actions" class="absolute inset-0" onPress={p.close} />
    <Command items={p.items} testID="action-panel" autoFocus placeholder={`${search}…`}
      ref={ref => field = ref} query={query()} onQueryChange={e => query.set(e.query)}
      accessibilityLabel={p.apps ? "Open With" : "Actions"} searchAccessibilityLabel={search}
      onSelect={({ id }) => p.run(id)} onCancel={p.close}
      class="absolute right-3 bottom-[52px] w-[296px] overflow-hidden rounded-[17px] border border-border bg-popover shadow-lg"
      searchBarClass="flex-row h-[42px] px-3 gap-2 items-center border-b border-border"
      searchPrefix={p.apps ? <Button testID="back-to-actions" accessibilityLabel="Back to actions" onPress={p.close}
        class="size-7 items-center justify-center rounded-lg hover:bg-keycap focus-visible:bg-accent"><Icon name="left" size={16} /></Button> : <Icon name="search" size={15} />}
      searchSuffix={<If when={!query() && (p.items?.length ?? 0) > 7}><Text class="text-xs text-muted-foreground">{p.items?.length}</Text></If>}
      searchClass="h-full flex-1 text-[14px] text-foreground placeholder:text-muted-foreground caret-primary"
      itemClass={actionRow} listClass="max-h-[254px] p-1.5"
      empty={<View class="flex-row items-center justify-center gap-2 py-2">
        <Text class="text-sm text-muted-foreground">{p.apps ? "No applications" : "No actions"}</Text>
        <Button testID="clear-actions" accessibilityLabel="Clear filter" class="rounded-lg px-2 py-1 hover:bg-keycap focus-visible:bg-accent"
          onPress={() => { query.set(""); field?.focus(); }}><Text class="text-[13px] text-primary">Clear filter</Text></Button>
      </View>}
      renderItem={entry => <View class="flex-1 flex-row gap-2.5 items-center">
        <Icon name={p.apps ? "open" : actionIcons[entry.id] ?? entry.id} size={16} />
        <Text tooltip={<Hint text={entry.label} />} class={`flex-1 text-[13px] line-clamp-1 ${destructive.has(entry.id) ? "text-destructive" : "text-foreground"}`}>{entry.label}</Text>
        <If when={entry.shortcutLabel}>{key => <Keys label={key()} />}</If>
      </View>} />
  </View>;
}
