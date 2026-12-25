import { Image, Text, View, keymap, resource, signal, type JSX } from "nsh";
import { Button, Command, type CommandProps, type CommandRef } from "nsh/base";
import { profile } from "../state/profile";
import { frosted, windowMaterial } from "./glass";
import { actionRow, compactRow, row, searchBar, searchText, sectionHeader } from "./tokens";

export type { CommandRef };

const destructive = new Set(["trash", "uninstall", "force-quit", "delete-link", "delete", "delete-all"]);

export function BackButton(p: { id: string; back: () => void }) {
  return <Button testID={p.id} accessibilityLabel="Back" onPress={p.back}
    class="px-2 h-7 items-center justify-center border border-border focus-visible:bg-accent">
    <Text class="text-[13px] text-foreground">←</Text>
  </Button>;
}

function ItemIcon(p: { id: string; kind: string; loadIcon?: (id: string) => Promise<string | null> }) {
  const image = resource(
    () => (p.loadIcon && (p.kind === "Application" || p.kind === "System Settings") ? p.id : null),
    id => p.loadIcon!(id),
  );
  return <If when={image.state() === "ready" ? image() : null}>
    {src => <Image src={src()} class="size-5" />}
  </If>;
}

export function Surface(p: { focused?: boolean; opaque?: boolean; children: JSX.Element }) {
  if (p.opaque) {
    return <View class="flex-1 overflow-hidden bg-background border border-border rounded-[18px]">{p.children}</View>;
  }
  return <View style={windowMaterial(p.focused ?? true, !!profile()?.reduceTransparency)}
    class="flex-1 overflow-hidden border border-border rounded-[22px]">{p.children}</View>;
}

export function Results(p: CommandProps & { loadIcon?: (id: string) => Promise<string | null> }) {
  return <Command {...p} autoFocus filterable={false} separator={false}
    testID="palette" accessibilityLabel="Bip results" searchAccessibilityLabel={p.placeholder} class="flex-1"
    searchBarClass={searchBar} searchClass={searchText}
    listClass="flex-1 px-2 py-1" itemClass={p.itemClass ?? (!p.query ? compactRow : row)}
    groupClass={sectionHeader}
    empty={p.empty ?? <View class="pt-16 items-center">
      <Text class="text-[14px] text-muted-foreground">No results</Text>
    </View>}
    renderItem={entry => (
      <View class="flex-1 flex-row items-center gap-2">
        <ItemIcon id={entry.id === "translating" ? "translate" : entry.id} kind={entry.keywords[0]} loadIcon={p.loadIcon} />
        <If when={entry.group === "Files"} else={
          <Text style={{ numberOfLines: 1 }} class="flex-1 text-[14px] text-foreground">{entry.label}</Text>
        }>
          <View class="flex-1">
            <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="text-[14px] text-foreground">{entry.label}</Text>
            <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="text-[11px] text-muted-foreground">{entry.keywords[1]}</Text>
          </View>
        </If>
        <If when={entry.keywords[0] === "Application" && entry.keywords[1] === "Running"}>
          <Text class="text-[11px] text-muted-foreground" accessibilityLabel="Running">•</Text>
        </If>
        <If when={entry.checked}><Text class="text-[11px] text-muted-foreground">★</Text></If>
        <If when={entry.group !== "Suggestions" && entry.group !== "Favorites" && entry.group !== "Files"}>
          <Text class="max-w-[180px] line-clamp-1 text-[12px] text-muted-foreground">{entry.keywords[0]}</Text>
        </If>
      </View>
    )} />;
}

export function Footer(p: { primary?: string; onRun: () => void; onActions: () => void; message: string }) {
  return (
    <View class="h-10 px-3 flex-row items-center gap-2 border-t border-border">
      <View class="h-full flex-1 flex-row items-center" desktop={{ windowDrag: true }}>
        <Text class="flex-1 line-clamp-1 text-[12px] text-muted-foreground">{p.message || "Bip"}</Text>
      </View>
      <If when={p.primary}>
        <Button onPress={p.onRun} testID="primary" accessibilityLabel={p.primary}
          class="h-7 flex-row gap-1.5 items-center px-2 border border-border focus-visible:bg-accent">
          <Text class="text-[12px] text-foreground">{p.primary}</Text>
          <Text class="text-[11px] text-muted-foreground">↵</Text>
        </Button>
        <Button onPress={p.onActions} testID="actions" accessibilityLabel="Actions"
          class="h-7 flex-row items-center gap-1.5 px-2 border border-border focus-visible:bg-accent">
          <Text class="text-[12px] text-muted-foreground">Actions</Text>
          <Text class="text-[11px] text-muted-foreground">{keymap.label("mod+k")}</Text>
        </Button>
      </If>
    </View>
  );
}

export function ClearSearch(p: { clear: () => void }) {
  return <Button testID="clear-search" accessibilityLabel="Clear search" onPress={p.clear}
    class="px-2 h-7 items-center justify-center border border-border focus-visible:bg-accent">
    <Text class="text-[13px] text-muted-foreground">×</Text>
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
      style={frosted()}
      class="absolute right-3 bottom-12 w-[248px] rounded-[14px] border border-border overflow-hidden"
      searchBarClass="flex-row h-9 px-2 gap-2 items-center border-b border-border"
      searchPrefix={p.apps ? <Button testID="back-to-actions" accessibilityLabel="Back to actions" onPress={p.close}
        class="px-1.5 h-6 items-center justify-center border border-border"><Text class="text-[12px] text-foreground">←</Text></Button> : undefined}
      searchClass="h-full flex-1 text-[13px] text-foreground placeholder:text-muted-foreground"
      itemClass={actionRow} listClass="max-h-[240px] p-1"
      empty={<View class="flex-row items-center justify-center gap-2 py-2">
        <Text class="text-[12px] text-muted-foreground">{p.apps ? "No applications" : "No actions"}</Text>
        <Button testID="clear-actions" accessibilityLabel="Clear filter" class="px-2 py-0.5 border border-border"
          onPress={() => { query.set(""); field?.focus(); }}><Text class="text-[12px] text-foreground">Clear filter</Text></Button>
      </View>}
      renderItem={entry => <View class="flex-1 flex-row gap-2 items-center">
        <Text class={`flex-1 text-[13px] line-clamp-1 ${destructive.has(entry.id) ? "text-destructive" : "text-foreground"}`}>{entry.label}</Text>
        <If when={entry.shortcutLabel}>{key => <Text class="text-[11px] text-muted-foreground">{key()}</Text>}</If>
      </View>} />
  </View>;
}
