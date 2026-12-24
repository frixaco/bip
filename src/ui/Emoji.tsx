import { List, Text, View, batch, cleanup, computed, effect, keymap, resource, signal, type InputRef, type ListRef } from "nsh";
import { Button, Dialog, Input, type CommandItem } from "nsh/base";
import { Bip } from "bip-native";
import { ActionPanel, ClearSearch, Footer } from "./index";
import { Control } from "./Controls";
import { searchBar, searchText } from "./tokens";

const columns = 10;
const toneNames = ["Light", "Medium-light", "Medium", "Medium-dark", "Dark"];

function toneLabel(symbol: string, showGlyph: boolean) {
  const names = Array.from(symbol, c => toneNames[c.codePointAt(0)! - 0x1f3fb]).filter(Boolean);
  return (showGlyph ? `${symbol}  ` : "") + (names.join(" + ") || "Default");
}

function unicode(symbol: string) {
  return Array.from(symbol, c => `U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}`).join(" ");
}

export function Emoji(p: { back: () => void; hide: () => void; settings: () => void }) {
  let field: InputRef | undefined;
  let grid: ListRef | undefined;
  let first = 0, last = 0, column = 0;
  let fromActions = false;
  let busy = false, disposed = false;
  cleanup(() => { disposed = true; });
  const query = signal("");
  const index = signal(0);
  const message = signal("");
  const panel = signal<"actions" | "paste-tone" | "copy-tone" | null>(null);
  const editing = signal("");
  const editError = signal("");
  const keywords = signal("");
  const saving = signal(false);
  const results = resource(query, text => Bip.emoji(text));
  const rows = computed(() => results.state() === "ready" ? results()! : []);
  const selected = computed(() => rows()[index()]);
  const pinned = computed(() => selected()?.group === "Pinned");
  const tones = computed(() => selected() ? Bip.tones(selected().target) : []);
  const hasTones = computed(() => tones().length > 0);
  const toneAction = () => panel() === "copy-tone" ? "Copy" : panel() === "paste-tone" ? "Paste" : null;
  const choices = computed(() => {
    const items: CommandItem[] = [
      { id: "paste", label: "Paste", shortcut: "enter" },
      { id: "copy", label: "Copy", shortcut: "mod+enter" },
      { id: "keep", label: "Paste and Keep Open", shortcut: "shift+mod+enter" },
    ];
    if (hasTones()) items.push(
      { id: "paste-tone", label: "Paste with Skin Tone…", shortcut: "alt+mod+v" },
      { id: "copy-tone", label: "Copy with Skin Tone…", shortcut: "alt+mod+c" },
    );
    items.push(
      { id: "code", label: "Copy Unicode", shortcut: "alt+shift+mod+c" },
      { id: pinned() ? "unpin" : "pin", label: pinned() ? "Unpin" : "Pin", shortcut: "mod+." },
      { id: "keywords", label: "Set Keywords…", shortcut: "mod+e" },
    );
    return items;
  });

  function select(next: number, preferred = next % columns) {
    column = preferred;
    index.set(next);
    message.set("");
  }

  function change(text: string) {
    query.set(text);
    select(0);
    grid?.scrollToOffset({ offset: 0, animated: false });
  }

  function clear() {
    change("");
    field?.focus();
  }

  function reveal(next: number) {
    if (next < first || next > last) {
      grid?.scrollToIndex({ index: next, viewPosition: next < first ? 0 : 1, animated: false });
    }
  }

  function move(delta: number) {
    field?.focus();
    const at = index(), count = rows().length;
    if (!count) return;
    // After scrolling away, resume in the nearest visible row, not pages away.
    if (at < first || at > last) {
      const edge = at < first ? first : last;
      return select(Math.min(edge - edge % columns + column, last, count - 1), column);
    }
    if (Math.abs(delta) === columns) {
      const start = at - at % columns + delta;
      if (start < 0 || start >= count) return;
      // Preserve the intended column on the way back up from a short row.
      select(Math.min(start + column, count - 1), column);
    } else {
      if (at + delta < 0 || at + delta >= count) return;
      select(at + delta);
    }
    reveal(index());
  }

  function close() {
    panel.set(null);
    field?.focus();
  }

  function toggle() {
    if (busy || editing()) return;
    if (panel()) close();
    else if (selected()) panel.set("actions");
  }

  async function customize(symbol: string, action: string, text = "") {
    if (busy || !symbol) return;
    busy = true;
    saving.set(true);
    message.set("");
    editError.set("");
    try {
      await Bip.customizeEmoji(symbol, action, text);
      if (disposed) return;
      editing.set("");
      // Keep the current page visible while rereading the updated pin order or keywords.
      const previous = rows();
      if (!previous.length) return results.refetch();
      const updated = await Bip.emoji(query());
      if (disposed || rows() !== previous) return;
      const current = selected()?.id;
      const found = updated.findIndex(row => row.id === current);
      const next = found >= 0 ? found : Math.max(0, Math.min(index(), updated.length - 1));
      batch(() => {
        results.mutate(updated);
        select(next);
      });
      if (updated.length) reveal(next);
    } catch (e) {
      if (!disposed) (editing() ? editError : message).set(String(e));
    } finally {
      busy = false;
      if (!disposed) saving.set(false);
    }
  }

  async function run(action: string, symbol = selected()?.target) {
    if (busy || !symbol || editing()) return;
    if (action === "copy-tone" || action === "paste-tone") {
      fromActions = panel() === "actions";
      return panel.set(action);
    }
    close();
    if (action === "pin" || action === "unpin") return customize(symbol, action);
    if (action === "keywords") {
      message.set("");
      editError.set("");
      keywords.set(selected()?.keywords ?? "");
      return editing.set(symbol);
    }
    busy = true;
    try {
      const result = await Bip.write(action === "code" ? unicode(symbol) : symbol, action === "paste" || action === "keep");
      if (disposed) return;
      message.set(result);
      if (!result && action !== "keep") p.hide();
    } catch (e) {
      if (!disposed) message.set(String(e));
    } finally {
      busy = false;
    }
  }

  effect(() => {
    if (editing()) return;
    keymap.bind({ "mod+k": toggle, "mod+,": () => p.settings() }, { when: "always" });
    if (panel()) return;
    keymap.bind({
      left: () => move(-1), right: () => move(1), up: () => move(-columns), down: () => move(columns),
    }, { when: "always", repeat: true });
    keymap.bind("escape", () => query() ? clear() : p.back(), { when: "always" });
    for (const item of choices()) {
      if (item.shortcut) keymap.bind(item.shortcut, () => run(item.id), { when: "always" });
    }
  });

  return <View class="flex-1">
    <View class={searchBar}>
      <Button testID="emoji-back" accessibilityLabel="Back" onPress={p.back}
        class="size-8 items-center justify-center rounded-lg hover:bg-keycap focus-visible:bg-accent">
        <Text class="text-xl text-muted-foreground">←</Text>
      </Button>
      <Input ref={ref => field = ref} testID="emoji" accessibilityLabel="Search emoji" autoFocus
        value={query()} onChange={({ value }) => change(value)} placeholder="Search emoji…" class={searchText} />
      <If when={query() && !panel()}><ClearSearch clear={clear} /></If>
    </View>
    <List ref={ref => grid = ref} testID="emoji-grid" accessibilityLabel="Emoji" class="flex-1 my-2.5" contentClass="px-4"
      each={rows()} numColumns={columns} estimatedItemSize={50} keyExtractor={row => row.id}
      viewabilityConfig={{ itemVisibleThreshold: 1 }} onViewableItemsChange={({ viewableItems }) => {
        first = viewableItems[0]?.index ?? 0;
        last = viewableItems.at(-1)?.index ?? 0;
      }}
      empty={<Text accessibilityLiveRegion="polite" class="pt-28 text-center text-[15px] text-muted-foreground">
        {results.loading() ? "Searching…" : results.error() ? "Couldn’t load emoji" : "No results"}
      </Text>}>
      {(row, at) => <Button testID={row().id} accessibilityLabel={row().group === "Pinned" ? `${row().label}, pinned` : row().label} selected={index() === at()}
        focusable={false} onMouseMove={() => { if (!panel() && !editing() && at() !== index()) select(at()); }}
        onPress={() => run("paste", row().target)}
        class="h-[50px] rounded-xl items-center justify-center selected:bg-accent active:bg-keycap">
        <If when={row().kind === "Emoji name"} else={<Text class="text-[30px] text-foreground">{row().target}</Text>}>
          <Text class="text-[11px] text-center text-muted-foreground line-clamp-3">{row().label}</Text>
        </If>
        <If when={row().group === "Pinned"}><View class="absolute top-1 right-1 size-1.5 rounded-full bg-primary" /></If>
      </Button>}
    </List>
    <Footer message={toneAction() ? `${toneAction()} with Skin Tone · ${selected()?.label}` :
      String(results.error() || message() || (pinned() ? `Pinned · ${selected().label}` : selected()?.label) || "Emoji")}
      primary={selected() ? toneAction() ?? "Paste" : undefined}
      onRun={() => run(panel() === "copy-tone" ? "copy" : "paste")} onActions={toggle} />
    <If when={panel() === "actions"}>
      <ActionPanel items={choices()} close={close} run={id => run(id)} />
    </If>
    <If when={toneAction()}>
      <ActionPanel items={tones().map(id => ({ id, label: toneLabel(id, selected()?.kind !== "Emoji name") }))}
        close={() => fromActions ? panel.set("actions") : close()}
        run={id => run(panel() === "paste-tone" ? "paste" : "copy", id)} />
    </If>
    <If when={editing()}>
      <Dialog testID="emoji-editor" accessibilityLabel="Set emoji keywords" animation="fade"
        class="m-auto w-[410px] gap-3 rounded-[17px] border border-border bg-popover p-5 shadow-lg"
        backdropClass="bg-transparent" closeOnBackdropPress={false} closeOnEscape={!saving()}
        onOpenChange={e => { if (!e.open) editing.set(""); }}>
        <Text class="text-[16px] font-semibold text-foreground">{`Keywords for ${selected()?.kind === "Emoji name" ? selected()?.label : editing()}`}</Text>
        <Text class="text-[13px] text-muted-foreground">Separate with commas. Leave blank to remove all keywords.</Text>
        <Input testID="emoji-keywords" accessibilityLabel="Keywords" placeholder="Keywords" value={keywords()}
          readonly={saving()} autoCorrect={false} submitBehavior="submit" onChange={e => keywords.set(e.value)}
          onSubmit={() => customize(editing(), "keywords", keywords())}
          class="h-8 rounded-lg bg-veil px-2.5 text-[13px] text-foreground placeholder:text-muted-foreground border border-border focus:border-primary caret-primary" />
        <If when={editError()}><Text class="text-sm text-destructive" accessibilityLiveRegion="polite">{editError()}</Text></If>
        <View class="flex-row justify-end gap-2">
          <Control id="emoji-cancel" label="Cancel" press={() => editing.set("")} disabled={saving()} />
          <Control id="emoji-save" label="Save" press={() => customize(editing(), "keywords", keywords())} selected disabled={saving()} />
        </View>
      </Dialog>
    </If>
  </View>;
}
