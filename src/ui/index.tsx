import { Image, Text, View, keymap, resource, token, type JSX } from "nsh";
import { Button, Command, type CommandProps, type CommandRef } from "nsh/base";
import { Bip } from "bip-native";
import { actionRow, compactRow, glass, row, searchBar, searchText } from "./tokens";

export type { CommandRef };

const paths: Record<string, string> = {
  search: "M17 17l5 5M19 11a8 8 0 1 1-16 0 8 8 0 1 1 16 0",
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

function Icon(p: { name: string; size: number; accent?: boolean }) {
  const svg = () => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="2"><path d="${paths[p.name] ?? paths.copy}"/></svg>`;
  return <Image src={`data:image/svg+xml,${encodeURIComponent(svg())}`}
    style={{ width: p.size, height: p.size, tintColor: token(p.accent ? "primary" : "muted-foreground") }} />;
}

function ItemIcon(p: { id: string; kind: string }) {
  const image = resource(() => p.kind === "Application" || p.kind === "System Settings" ? p.id : null, id => Bip.icon(id));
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

export function Results(p: CommandProps) {
  return <Command {...p} autoFocus filterable={false} separator={false}
    testID="palette" accessibilityLabel="Bip results" searchAccessibilityLabel="Search Bip"
    placeholder={p.placeholder ?? "Search or calculate…"} class="flex-1"
    searchPrefix={p.searchPrefix ?? <Icon name="search" size={21} />}
    searchBarClass={searchBar} searchClass={searchText}
    listClass="flex-1 px-[9px] pb-2" itemClass={p.itemClass ?? (!p.query ? compactRow : row)}
    groupClass="h-[32px] justify-center px-3 text-[12px] font-medium text-muted-foreground"
    empty={p.empty ?? <View class="absolute inset-x-0 top-[136px] items-center gap-3">
      <Icon name="search" size={26} /><Text class="text-[15px] text-muted-foreground">No results</Text>
    </View>}
    renderItem={entry => (
      <View class="flex-1 flex-row items-center gap-3">
        <ItemIcon id={entry.id === "translating" ? "translate" : entry.id} kind={entry.keywords[0]} />
        <Text style={{ numberOfLines: 1 }} class={entry.id === "calc" || entry.id === "translate" ? "flex-1 text-[20px] font-semibold text-foreground" : "flex-1 text-[15px] font-medium text-foreground"}>{entry.label}</Text>
        <If when={entry.keywords[0] === "Application" && entry.keywords[1] === "Running"}>
          <View class="size-[6px] rounded-full bg-primary" accessibilityLabel="Running" />
        </If>
        <If when={entry.checked}><Icon name="favorite" size={14} /></If>
        <If when={entry.group !== "Suggestions" && entry.group !== "Favorites" && entry.keywords[1] !== "preview"}>
          <Text class="max-w-[200px] line-clamp-1 text-[13px] text-muted-foreground">{entry.group === "Files" && entry.keywords[1] || entry.keywords[0]}</Text>
        </If>
      </View>
    )} />;
}

export function Footer(p: { primary?: string; onRun: () => void; onActions: () => void; message: string }) {
  return (
    <View class="h-[46px] px-[15px] flex-row items-center border-t border-border">
      <View class="flex-1 flex-row items-center gap-2 pl-1" desktop={{windowDrag:true}}>
        <View class="h-[16px] flex-row items-center gap-[2px]">
          <Each of={[8, 16, 12, 6]}>{h => <View class="w-[3px] rounded-full bg-primary" style={{height: h()}} />}</Each>
        </View>
        <Text class="flex-1 line-clamp-1 text-[13px] text-muted-foreground font-medium">{p.message || "Bip"}</Text>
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

export function ActionPanel(p: { items: CommandProps["items"]; close: () => void; run: (id: string) => void }) {
  return <View class="absolute inset-0">
    <Button testID="dismiss" accessibilityLabel="Dismiss actions" class="absolute inset-0" onPress={p.close} />
    <Command items={p.items} testID="action-panel" autoFocus placeholder="Search actions…"
      accessibilityLabel="Actions" searchAccessibilityLabel="Search actions"
      onSelect={({ id }) => p.run(id)} onCancel={p.close}
      class="absolute right-3 bottom-[52px] w-[282px] overflow-hidden rounded-[17px] border border-border bg-popover shadow-lg"
      searchBarClass="flex-row h-[42px] px-4 gap-2 items-center border-b border-border"
      searchPrefix={<Icon name="search" size={15} />}
      searchClass="h-full flex-1 text-[14px] text-foreground placeholder:text-muted-foreground caret-primary"
      itemClass={actionRow} listClass="max-h-[254px] p-1.5"
      empty={<Text class="text-center pb-4 text-sm text-muted-foreground">No actions</Text>}
      renderItem={entry => <View class="flex-1 flex-row gap-2.5 items-center">
        <Icon name={entry.id} size={16} />
        <Text class="flex-1 text-[13px] text-foreground">{entry.label}</Text>
        <If when={entry.shortcutLabel}>{key => <Keys label={key()} />}</If>
      </View>} />
  </View>;
}
