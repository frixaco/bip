import { Image, Text, View, keymap, resource, token, type JSX } from "nsh";
import { Button, Command, type CommandProps, type CommandRef } from "nsh/base";
import { Bip } from "bip-native";
import { actionRow, compactRow, glass, row, searchBar, searchText } from "./tokens";

export type { CommandRef };

const paths: Record<string, string> = {
  search: "M17 17l5 5M19 11a8 8 0 1 1-16 0 8 8 0 1 1 16 0",
  open: "M7 17 18 6M8 6h10v10",
  reveal: "M3 19V5h7l2 3h9v11z",
  favorite: "M12 2l3 6.5 7 1-5 5 1 7-6-3-6 3 1-7-5-5 7-1z",
  unfavorite: "M5 12h14",
  copy: "M8 8h12v13H8zM4 16V3h11",
  use: "M4 12h15m-6-6 6 6-6 6",
  globe: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M2 12h20M12 2C6 7 6 17 12 22 18 17 18 7 12 2",
  calc: "M5 9h14M5 15h14",
  error: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 7v6M12 17v.1",
  quit: "M12 2v8M6 5a9 9 0 1 0 12 0",
  file: "M6 2h8l5 5v15H6zM14 2v6h5",
};

function Icon(p: { name: string; size: number; accent?: boolean }) {
  const svg = () => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="2"><path d="${paths[p.name] ?? paths.copy}"/></svg>`;
  return <Image src={`data:image/svg+xml,${encodeURIComponent(svg())}`}
    style={{ width: p.size, height: p.size, tintColor: token(p.accent ? "primary" : "muted-foreground") }} />;
}

function ItemIcon(p: { id: string; kind: string }) {
  const image = resource(() => p.kind === "Application" || p.kind === "System Settings" ? p.id : null, id => Bip.icon(id));
  const fallback = () => p.kind === "Quicklink" ? "globe" : p.id in paths ? p.id : "file";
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
    placeholder="Search or calculate…" class="flex-1"
    searchPrefix={<Icon name="search" size={21} />}
    searchBarClass={searchBar} searchClass={searchText}
    listClass="flex-1 px-[9px] pb-2" itemClass={p.items?.[0]?.group === "Favorites" ? compactRow : row}
    groupClass="h-[32px] justify-center px-3 text-[12px] font-medium text-muted-foreground"
    empty={<View class="absolute inset-x-0 top-[160px] items-center gap-3">
      <Icon name="search" size={26} /><Text class="text-[15px] text-muted-foreground">No results</Text>
    </View>}
    renderItem={entry => (
      <View class="flex-1 flex-row items-center gap-3">
        <ItemIcon id={entry.id} kind={entry.keywords[0]} />
        <Text style={{ numberOfLines: 1 }} class={entry.id === "calc" ? "flex-1 text-[20px] font-semibold text-foreground" : "flex-1 text-[15px] font-medium text-foreground"}>{entry.label}</Text>
        <If when={entry.checked}><Icon name="favorite" size={14} /></If>
        <If when={entry.group !== "Suggestions" && entry.group !== "Favorites"}>
          <Text class="max-w-[200px] line-clamp-1 text-[13px] text-muted-foreground">{entry.keywords[1] || entry.keywords[0]}</Text>
        </If>
      </View>
    )} />;
}

export function Footer(p: { primary?: string; onRun: () => void; onActions: () => void; message: string }) {
  return (
    <View class="h-[46px] px-[15px] flex-row items-center border-t border-border">
      <View class="flex-1 flex-row items-center gap-2 pl-1">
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
