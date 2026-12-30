import { Text, View, signal, type JSX } from "nsh";
import { Button, Command, type CommandItem, type CommandProps, type CommandRef } from "nsh/base";
import { profile } from "../state/profile";
import { frosted, windowMaterial } from "./glass";
import { Icon, type IconName } from "./Icons";
import { focusOnPaletteOpen } from "./paletteFocus";
import { actionRow, popoverSurface, sectionHeader } from "./tokens";

export type { CommandRef };
export * from "./Icons";
export * from "./Controls";

const DESTRUCTIVE_ACTIONS = new Set([
  "trash",
  "uninstall",
  "force-quit",
  "delete-link",
  "delete",
  "delete-all",
  "range",
  "clear-history",
  "empty-trash",
  "remove",
]);

const ACTION_ICONS: Record<string, IconName> = {
  copy: "copy",
  "copy-file": "copy",
  "copy-image-text": "copy",
  name: "copy",
  path: "copy",
  bundle: "copy",
  equation: "copy",
  link: "copy",
  deeplink: "link",
  duplicate: "copy",
  "duplicate-link": "copy",
  "copy-raw": "hash",
  unformatted: "hash",
  "paste-plain": "hash",
  code: "hash",
  paste: "paste",
  "paste-file": "paste",
  keep: "paste",
  "paste-png": "image",
  "paste-tone": "palette",
  "copy-tone": "palette",
  open: "external-link",
  view: "external-link",
  "open-with": "external-link",
  globe: "globe",
  "save-link": "link",
  run: "play",
  start: "play",
  enable: "play",
  extension: "play",
  extend: "plus",
  play: "play",
  reveal: "folder",
  contents: "folder",
  files: "folder",
  "quick-look": "eye",
  hidden: "eye",
  "show-widgets": "eye",
  pin: "pin",
  unpin: "pin",
  favorite: "star",
  unfavorite: "star",
  edit: "edit",
  "edit-link": "edit",
  rename: "edit",
  keywords: "edit",
  share: "share",
  restart: "refresh",
  "restart-app": "refresh",
  refresh: "refresh",
  rates: "refresh",
  swap: "refresh",
  forget: "refresh",
  quit: "stop",
  "quit-app": "stop",
  stop: "stop",
  pause: "stop",
  disable: "power",
  terminal: "terminal",
  info: "info",
  assign: "keyboard",
  settings: "gear",
  permissions: "gear",
  request: "unlock",
  toggle: "sliders",
  filter: "sliders",
  use: "search",
  fill: "search",
  insert: "search",
  history: "calculator",
  exclude: "x",
  hide: "x",
  "hide-widgets": "x",
  larger: "plus",
  smaller: "minus",
  "move-up": "sliders",
  "move-down": "sliders",
  up: "sliders",
  down: "sliders",
  left: "arrow-left",
  right: "chevron-right",
  previous: "arrow-left",
  next: "chevron-right",
  all: "grid",
  text: "file",
  email: "mail",
  image: "image",
  color: "palette",
};

const NORMAL_GROUP = "__bip_actions";
const DESTRUCTIVE_GROUP = "__bip_destructive";

export function isDestructiveAction(id: string): boolean {
  return DESTRUCTIVE_ACTIONS.has(id);
}

export function actionIcon(id: string): IconName {
  if (DESTRUCTIVE_ACTIONS.has(id)) return "trash";
  return ACTION_ICONS[id] ?? "chevron-right";
}

export function orderActions(items: readonly CommandItem[]): CommandItem[] {
  const normal: CommandItem[] = [];
  const danger: CommandItem[] = [];
  for (const item of items) {
    const clean: CommandItem = { ...item, shortcut: undefined };
    if (isDestructiveAction(item.id)) {
      danger.push({ ...clean, group: DESTRUCTIVE_GROUP });
    } else {
      normal.push({ ...clean, group: item.group ?? NORMAL_GROUP });
    }
  }
  return normal.concat(danger);
}

export function BackButton(p: { id: string; back: () => void }) {
  return (
    <Button
      testID={p.id}
      accessibilityLabel="Back"
      onPress={p.back}
      class="px-2 h-7 rounded-[8px] items-center justify-center border border-border hover:bg-secondary focus-visible:bg-accent"
    >
      <Icon name="arrow-left" size={14} tone="foreground" />
    </Button>
  );
}

export function Surface(p: { focused?: boolean; opaque?: boolean; children: JSX.Element }) {
  if (p.opaque) {
    return <View class="flex-1 overflow-hidden bg-background border border-border rounded-[18px]">{p.children}</View>;
  }
  return (
    <View
      style={windowMaterial(p.focused ?? true, !!profile()?.reduceTransparency)}
      class="flex-1 overflow-hidden border border-border rounded-[22px]"
    >
      {p.children}
    </View>
  );
}

export function ClearSearch(p: { clear: () => void }) {
  return (
    <Button
      testID="clear-search"
      accessibilityLabel="Clear search"
      onPress={p.clear}
      class="size-7 rounded-[8px] items-center justify-center hover:bg-secondary focus-visible:bg-accent"
    >
      <Icon name="x" size={14} tone="muted" />
    </Button>
  );
}

export function ActionPanel(p: {
  items: CommandProps["items"];
  close: () => void;
  run: (id: string) => void;
  apps?: boolean;
}) {
  let field: CommandRef | undefined;
  focusOnPaletteOpen(() => field);
  const query = signal("");
  const search = () => (p.apps ? "Search applications" : "Search actions");
  const ordered = () =>
    p.apps
      ? (p.items ?? []).map(item => ({ ...item, shortcut: undefined }))
      : orderActions(p.items ?? []);
  return (
    <View class="absolute inset-0">
      <Button testID="dismiss" accessibilityLabel="Dismiss actions" class="absolute inset-0" onPress={p.close} />
      <Command
        items={ordered()}
        testID="action-panel"
        autoFocus
        separator={!p.apps}
        placeholder={`${search()}…`}
        ref={ref => { field = ref; }}
        query={query()}
        onQueryChange={e => query.set(e.query)}
        accessibilityLabel={p.apps ? "Open With" : "Actions"}
        searchAccessibilityLabel={search()}
        onSelect={({ id }) => p.run(id)}
        onCancel={p.close}
        style={frosted()}
        class={`absolute right-3 bottom-12 w-[248px] ${popoverSurface}`}
        searchBarClass="flex-row h-9 px-2.5 gap-2 items-center border-b border-divider"
        searchPrefix={
          p.apps ? (
            <Button
              testID="back-to-actions"
              accessibilityLabel="Back to actions"
              onPress={p.close}
              class="size-6 rounded-[6px] items-center justify-center border border-border hover:bg-secondary"
            >
              <Icon name="arrow-left" size={12} tone="foreground" />
            </Button>
          ) : (
            <Icon name="search" size={13} tone="muted" />
          )
        }
        searchClass="h-full flex-1 text-[13px] text-popover-foreground placeholder:text-muted-foreground"
        itemClass={actionRow}
        listClass="max-h-[260px] p-1"
        separatorClass="h-px my-1 mx-2 bg-divider"
        renderGroup={group =>
          group.heading === NORMAL_GROUP || group.heading === DESTRUCTIVE_GROUP ? (
            <View />
          ) : (
            <Text class={sectionHeader}>{group.heading}</Text>
          )
        }
        empty={
          <View class="flex-row items-center justify-center gap-2 py-2.5">
            <Text class="text-[12px] text-muted-foreground">{p.apps ? "No applications" : "No actions"}</Text>
            <If when={query().length > 0}>
              <Button
                testID="clear-actions"
                accessibilityLabel="Clear filter"
                class="px-2 py-0.5 rounded-[6px] border border-border hover:bg-secondary"
                onPress={() => { query.set(""); field?.focus(); }}
              >
                <Text class="text-[12px] text-foreground">Clear filter</Text>
              </Button>
            </If>
          </View>
        }
        renderItem={entry => {
          const danger = !p.apps && isDestructiveAction(entry.id);
          return (
            <View class="flex-1 flex-row gap-2.5 items-center">
              <If when={!p.apps}>
                <Icon
                  name={actionIcon(entry.id)}
                  size={14}
                  tone={danger ? "destructive" : "secondary"}
                  testID={`action-icon-${entry.id}`}
                  accessibilityLabel={`${entry.label} icon`}
                />
              </If>
              <Text
                testID={`action-label-${entry.id}`}
                class={`flex-1 text-[13px] line-clamp-1 ${danger ? "text-destructive" : "text-popover-foreground"}`}
              >
                {entry.label}
              </Text>
            </View>
          );
        }}
      />
    </View>
  );
}
