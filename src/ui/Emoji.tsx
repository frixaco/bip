import { List, Text, View, cleanup, computed, effect, keymap, resource, signal, type InputRef, type ListRef } from "nsh";
import { Button, Dialog, Input, type CommandItem } from "nsh/base";
import { Bip } from "bip-native";
import { ActionPanel, Footer } from "./index";
import { Control, Field } from "./Controls";
import { searchBar, searchText } from "./tokens";

const columns = 10;
const toneNames = ["Light", "Medium-light", "Medium", "Medium-dark", "Dark"];

function toneLabel(symbol: string) {
  const names = Array.from(symbol, c => toneNames[c.codePointAt(0)! - 0x1f3fb]).filter(Boolean);
  return `${symbol}  ${names.join(" + ") || "Default"}`;
}

function unicode(symbol: string) {
  return Array.from(symbol, c => `U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}`).join(" ");
}

export function Emoji(p: { back: () => void; hide: () => void; settings: () => void }) {
  let field: InputRef | undefined;
  let grid: ListRef | undefined;
  let first = 0, last = 0;
  let fromActions = false;
  let busy = false, disposed = false;
  cleanup(() => { disposed = true; });
  const query = signal("");
  const index = signal(0);
  const message = signal("");
  const panel = signal<"actions" | "paste-tone" | "copy-tone" | null>(null);
  const editing = signal("");
  const keywords = signal("");
  const saving = signal(false);
  const results = resource(query, text => Bip.emoji(text));
  const rows = computed(() => results.state() === "ready" ? results()! : []);
  const selected = computed(() => rows()[index()]);
  const pinned = computed(() => selected()?.group === "Pinned");
  const tones = computed(() => selected() ? Bip.tones(selected().target) : []);
  const hasTones = computed(() => tones().length > 0);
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

  function change(text: string) {
    query.set(text);
    index.set(0);
    message.set("");
    grid?.scrollToOffset({ offset: 0, animated: false });
  }

  function move(delta: number) {
    const next = index() + delta;
    if (next < 0 || next >= rows().length) return;
    index.set(next);
    message.set("");
    if (next < first || next > last) {
      grid?.scrollToIndex({ index: next, viewPosition: next < first ? 0 : 1, animated: false });
    }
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
    try {
      await Bip.customizeEmoji(symbol, action, text);
      if (disposed) return;
      editing.set("");
      change(query());
      results.refetch();
    } catch (e) {
      if (!disposed) message.set(String(e));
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
    keymap.bind("escape", () => query() ? change("") : p.back(), { when: "always" });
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
    </View>
    <List ref={ref => grid = ref} testID="emoji-grid" accessibilityLabel="Emoji" class="flex-1" contentClass="px-4 py-2"
      each={rows()} numColumns={columns} estimatedItemSize={50} keyExtractor={row => row.id}
      viewabilityConfig={{ itemVisibleThreshold: 1 }} onViewableItemsChange={({ viewableItems }) => {
        first = viewableItems[0]?.index ?? 0;
        last = viewableItems.at(-1)?.index ?? 0;
      }}
      empty={<Text class="pt-24 text-center text-[15px] text-muted-foreground">
        {results.loading() ? "Searching…" : results.error() ? "Couldn’t load emoji" : "No results"}
      </Text>}>
      {(row, at) => <Button testID={row().id} accessibilityLabel={row().group === "Pinned" ? `${row().label}, pinned` : row().label} selected={index() === at()}
        onMouseEnter={() => { if (!panel() && !editing()) index.set(at()); }} onPress={() => run("paste", row().target)}
        class="h-[50px] rounded-xl items-center justify-center hover:bg-keycap focus-visible:bg-accent selected:bg-accent active:bg-keycap">
        <Text class="text-[30px] text-foreground">{row().target}</Text>
        <If when={row().group === "Pinned"}><View class="absolute top-1 right-1 size-1.5 rounded-full bg-primary" /></If>
      </Button>}
    </List>
    <Footer message={String(results.error() || message() || (pinned() ? `Pinned · ${selected().label}` : selected()?.label) || "Emoji")}
      primary={selected() ? "Paste" : undefined} onRun={() => run("paste")} onActions={toggle} />
    <If when={panel() === "actions"}>
      <ActionPanel items={choices()} close={close} run={id => run(id)} />
    </If>
    <If when={panel() === "paste-tone" || panel() === "copy-tone"}>
      <ActionPanel items={tones().map(id => ({ id, label: toneLabel(id) }))}
        close={() => fromActions ? panel.set("actions") : close()}
        run={id => run(panel() === "paste-tone" ? "paste" : "copy", id)} />
    </If>
    <If when={editing()}>
      <Dialog testID="emoji-editor" accessibilityLabel="Set emoji keywords" animation="fade"
        class="m-auto w-[410px] gap-3 rounded-[17px] border border-border bg-popover p-5 shadow-lg"
        backdropClass="bg-transparent" closeOnBackdropPress={false} closeOnEscape={!saving()}
        onOpenChange={e => { if (!e.open) editing.set(""); }}>
        <Text class="text-[16px] font-semibold text-foreground">{`Keywords for ${editing()}`}</Text>
        <Text class="text-[13px] text-muted-foreground">Separate keywords with commas. Clear the field to remove them.</Text>
        <View class="flex-row">
          <Field id="emoji-keywords" label="Keywords" value={keywords()} set={keywords.set}
            submit={() => customize(editing(), "keywords", keywords())} />
        </View>
        <If when={message()}><Text class="text-sm text-destructive" accessibilityLiveRegion="polite">{message()}</Text></If>
        <View class="flex-row justify-end gap-2">
          <Control id="emoji-cancel" label="Cancel" press={() => editing.set("")} disabled={saving()} />
          <Control id="emoji-save" label="Save" press={() => customize(editing(), "keywords", keywords())} selected disabled={saving()} />
        </View>
      </Dialog>
    </If>
  </View>;
}
