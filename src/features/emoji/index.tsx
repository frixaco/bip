import { List, Scroll, Storage, Text, View, batch, cleanup, computed, effect, keymap, resource, signal, type InputRef, type ListRef } from "nsh";
import { Button, Dialog, Input, type CommandItem } from "nsh/base";
import { Bip } from "bip-native";
import {
  ActionPanel,
  BackButton,
  ClearSearch,
  Control,
  Dropdown,
  HelpButton,
  Icon,
  IconButton,
  type DropdownOption,
  type ShortcutHint,
} from "../../ui";
import { focusOnPaletteOpen } from "../../ui/paletteFocus";
import { dialogSurface, inputBase, searchBar, searchText } from "../../ui/tokens";

const columns = 10;
const toneNames = ["Light", "Medium-light", "Medium", "Medium-dark", "Dark"];
const toneModifiers = [0x1f3fb, 0x1f3fc, 0x1f3fd, 0x1f3fe, 0x1f3ff];

const TONE_OPTIONS: DropdownOption[] = [
  { value: "default", label: "Default" },
  { value: "0", label: "Light" },
  { value: "1", label: "Medium-light" },
  { value: "2", label: "Medium" },
  { value: "3", label: "Medium-dark" },
  { value: "4", label: "Dark" },
];
const TONE_STORAGE_KEY = "bip.emoji.skinTone";
const VALID_TONES = new Set(TONE_OPTIONS.map(option => option.value));

const CATEGORIES = [
  { id: "", label: "All" },
  { id: "smileys", label: "Smileys" },
  { id: "people", label: "People" },
  { id: "animals", label: "Animals" },
  { id: "food", label: "Food" },
  { id: "travel", label: "Travel" },
  { id: "activities", label: "Activities" },
  { id: "objects", label: "Objects" },
  { id: "symbols", label: "Symbols" },
  { id: "flags", label: "Flags" },
] as const;

const EMOJI_SHORTCUTS: readonly ShortcutHint[] = [
  { label: "Paste emoji", keys: "↵" },
  { label: "Copy emoji", keys: "⌘↵" },
  { label: "Paste and keep open", keys: "⇧⌘↵" },
  { label: "Actions menu", keys: "⌘K" },
  { label: "Pin / Unpin", keys: "⌘." },
  { label: "Set keywords", keys: "⌘E" },
  { label: "Skin tone paste", keys: "⌥⌘V" },
  { label: "Back", keys: "Esc" },
];

function toneLabel(symbol: string, showGlyph: boolean) {
  const names = Array.from(symbol, c => toneNames[c.codePointAt(0)! - 0x1f3fb]).filter(Boolean);
  return (showGlyph ? `${symbol}  ` : "") + (names.join(" + ") || "Default");
}

function unicode(symbol: string) {
  return Array.from(symbol, c => `U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}`).join(" ");
}

function applyPreferredTone(symbol: string, preferredTone: string): string {
  if (preferredTone === "default") return symbol;
  const idx = Number(preferredTone);
  const code = toneModifiers[idx];
  if (!code) return symbol;
  const variants = Bip.tones(symbol);
  if (!Array.isArray(variants)) return symbol;
  const match = variants.find(variant => {
    const mods = Array.from(variant, ch => ch.codePointAt(0)!).filter(cp => cp >= 0x1f3fb && cp <= 0x1f3ff);
    return mods.length > 0 && mods.every(cp => cp === code);
  });
  return match ?? symbol;
}

export function Emoji(p: { back: () => void; settings: () => void; hide: () => void; show: () => void }) {
  let field: InputRef | undefined;
  let grid: ListRef | undefined;
  let first = 0, last = 0, column = 0;
  let fromActions = false;
  let busy = false, disposed = false;
  cleanup(() => { disposed = true; });

  const query = signal("");
  const preferredTone = signal("default");
  const index = signal(0);
  const message = signal("");
  const panel = signal<"actions" | "paste-tone" | "copy-tone" | null>(null);
  const editing = signal("");
  const editError = signal("");
  const keywords = signal("");
  const saving = signal(false);

  focusOnPaletteOpen(() => panel() || editing() ? undefined : field);

  let toneChosen = false;
  void Storage.getItem(TONE_STORAGE_KEY).then(saved => {
    if (!disposed && !toneChosen && saved && VALID_TONES.has(saved)) {
      preferredTone.set(saved);
    }
  }).catch(() => {});

  function setPreferredTone(next: string) {
    if (!VALID_TONES.has(next)) return;
    toneChosen = true;
    preferredTone.set(next);
    void Storage.setItem(TONE_STORAGE_KEY, next).catch(() => {});
  }

  const results = resource(query, text => Bip.emoji(text));
  const rows = computed(() => results.state() === "ready" ? results()! : []);
  const selected = computed(() => rows()[index()]);
  const pinned = computed(() => selected()?.group === "Pinned");
  const hasPins = computed(() => rows()[0]?.group === "Pinned");
  const tones = computed(() => selected() ? Bip.tones(selected().target) : []);
  const hasTones = computed(() => tones().length > 0);
  const toneAction = () => panel() === "copy-tone" ? "Copy" : panel() === "paste-tone" ? "Paste" : null;
  const choices = computed(() => {
    const items: CommandItem[] = [
      { id: "paste", label: "Paste", shortcut: "enter" },
      { id: "copy", label: "Copy", shortcut: "mod+enter" },
      { id: "keep", label: "Paste and Keep Open", shortcut: "shift+mod+enter" },
    ];
    if (hasTones()) {
      items.push(
        { id: "paste-tone", label: "Paste with Skin Tone…", shortcut: "alt+mod+v" },
        { id: "copy-tone", label: "Copy with Skin Tone…", shortcut: "alt+mod+c" },
      );
    }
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
    first = 0;
    last = 0;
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
    const visibleFirst = Math.min(first, count - 1);
    const visibleLast = Math.min(last, count - 1);
    if (visibleLast > visibleFirst && (at < visibleFirst || at > visibleLast)) {
      const edge = at < visibleFirst ? visibleFirst : visibleLast;
      return select(Math.min(edge - edge % columns + column, visibleLast, count - 1), column);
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

  function closeEditor() {
    editing.set("");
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
      if (editing()) closeEditor();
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

  async function run(action: string, symbol?: string) {
    const base = symbol ?? selected()?.target;
    if (busy || !base || editing()) return;
    if (action === "copy-tone" || action === "paste-tone") {
      fromActions = panel() === "actions";
      return panel.set(action);
    }
    close();
    if (action === "pin" || action === "unpin") return customize(base, action);
    if (action === "keywords") {
      message.set("");
      editError.set("");
      keywords.set(selected()?.keywords ?? "");
      return editing.set(base);
    }
    const resolved = symbol ? symbol : applyPreferredTone(base, preferredTone());
    const submitted = query();
    busy = true;
    try {
      if (action !== "keep") p.hide();
      const result = await Bip.write(action === "code" ? unicode(resolved) : resolved, action === "paste" || action === "keep");
      if (disposed) return;
      if (result && action !== "keep") p.show();
      if (!result && submitted && query() === submitted) change("");
      message.set(result);
    } catch (e) {
      if (disposed) return;
      if (action !== "keep") p.show();
      message.set(String(e));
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

  const activeCategory = computed(() => query().trim().toLowerCase());
  const statusLabel = computed(() =>
    toneAction()
      ? `${toneAction()} with Skin Tone · ${selected()?.label}`
      : String(results.error() || message() || (pinned() ? `Pinned · ${selected().label}` : selected()?.label) || ""),
  );

  return (
    <View class="flex-1">
      <View class={searchBar} desktop={{ windowDrag: true }}>
        <View desktop={{ windowDrag: false }}>
          <BackButton id="emoji-back" back={p.back} />
        </View>
        <Icon name="search" size={16} tone="muted" />
        <Input
          ref={ref => { field = ref; }}
          testID="emoji"
          accessibilityLabel="Search emoji"
          autoFocus
          value={query()}
          onChange={({ value }) => change(value)}
          placeholder="Search emoji…"
          desktop={{ windowDrag: false }}
          class={searchText}
        />
        <If when={query() && !panel()}>
          <View desktop={{ windowDrag: false }}>
            <ClearSearch clear={clear} />
          </View>
        </If>
        <View class="flex-row items-center gap-2" desktop={{ windowDrag: false }}>
          <Text class="text-[12px] text-secondary-foreground">Skin tone</Text>
          <Dropdown
            id="emoji-tone-picker"
            label="Skin tone"
            value={preferredTone()}
            set={setPreferredTone}
            options={TONE_OPTIONS}
            class="min-w-[124px]"
          />
        </View>
      </View>

      <Scroll
        horizontal
        scrollbar={false}
        testID="emoji-sections"
        accessibilityLabel="Emoji categories"
        class="border-b border-divider"
        contentClass="px-3 py-1.5 flex-row items-center gap-1"
      >
        <If when={hasPins()}>
          <IconButton
            id="emoji-pinned-badge"
            label="Jump to pinned emoji"
            icon="pin"
            press={() => { select(0); reveal(0); }}
          />
        </If>
        <Each of={CATEGORIES}>
          {cat => (
            <Button
              testID={`emoji-cat-${cat().id || "all"}`}
              accessibilityLabel={cat().label}
              selected={activeCategory() === cat().id}
              onPress={() => { change(cat().id); field?.focus(); }}
              class="h-[26px] px-2 items-center justify-center rounded-[8px] hover:bg-secondary focus-visible:bg-secondary selected:bg-accent"
            >
              <Text class={activeCategory() === cat().id ? "text-[12px] font-medium text-foreground" : "text-[12px] text-secondary-foreground"}>{cat().label}</Text>
            </Button>
          )}
        </Each>
      </Scroll>

      <List
        ref={ref => { grid = ref; }}
        testID="emoji-grid"
        accessibilityLabel="Emoji"
        class="flex-1 py-2"
        contentClass="px-3"
        each={rows()}
        numColumns={columns}
        estimatedItemSize={46}
        keyExtractor={row => row.id}
        viewabilityConfig={{ itemVisibleThreshold: 1 }}
        onViewableItemsChange={({ viewableItems }) => {
          first = viewableItems[0]?.index ?? 0;
          last = viewableItems.at(-1)?.index ?? 0;
        }}
        empty={
          <Text accessibilityLiveRegion="polite" class="pt-36 text-center text-[14px] text-muted-foreground">
            {results.loading() ? "Searching…" : results.error() ? "Couldn’t load emoji" : "No results"}
          </Text>
        }
      >
        {(row, at) => (
          <Button
            testID={row().id}
            accessibilityLabel={row().group === "Pinned" ? `${row().label}, pinned` : row().label}
            selected={index() === at()}
            focusable={false}
            onMouseMove={() => { if (!panel() && !editing() && at() !== index()) select(at()); }}
            onPress={() => run("paste", applyPreferredTone(row().target, preferredTone()))}
            class="h-11 m-0.5 rounded-[10px] border border-transparent items-center justify-center hover:bg-secondary selected:bg-primary-soft selected:border-primary-border"
          >
            <If when={row().kind === "Emoji name"} else={<Text class="text-[24px] text-foreground">{applyPreferredTone(row().target, preferredTone())}</Text>}>
              <Text class="text-[10px] text-center text-muted-foreground line-clamp-3">{row().label}</Text>
            </If>
            <If when={row().group === "Pinned"}>
              <View class="absolute top-1 right-1">
                <Icon name="pin" size={9} tone="primary" />
              </View>
            </If>
          </Button>
        )}
      </List>

      <View class="px-4 pb-2.5 pt-1 flex-row items-center justify-between gap-2">
        <Text testID="emoji-status" class="flex-1 line-clamp-1 text-[12px] text-muted-foreground">
          {statusLabel()}
        </Text>
        <HelpButton id="emoji-help" shortcuts={EMOJI_SHORTCUTS} />
      </View>

      <If when={panel() === "actions"}>
        <ActionPanel items={choices()} close={close} run={id => void run(id)} />
      </If>
      <If when={toneAction()}>
        <ActionPanel
          picker="skin tones"
          items={tones().map(id => ({ id, label: toneLabel(id, selected()?.kind !== "Emoji name") }))}
          close={() => fromActions ? panel.set("actions") : close()}
          run={id => void run(panel() === "paste-tone" ? "paste" : "copy", id)}
        />
      </If>
      <If when={editing()}>
        <Dialog
          testID="emoji-editor"
          accessibilityLabel="Set emoji keywords"
          class={`m-auto w-[400px] ${dialogSurface} p-4 gap-3`}
          backdropClass="bg-blackout/45"
          closeOnBackdropPress={false}
          closeOnEscape={!saving()}
          onOpenChange={e => { if (!e.open) closeEditor(); }}
        >
          <Text class="text-[14px] font-medium text-popover-foreground">
            {`Keywords for ${selected()?.kind === "Emoji name" ? selected()?.label : editing()}`}
          </Text>
          <Text class="text-[12px] text-secondary-foreground">
            Separate with commas. Leave blank to remove custom keywords.
          </Text>
          <Input
            testID="emoji-keywords"
            accessibilityLabel="Keywords"
            placeholder="Keywords"
            autoFocus
            value={keywords()}
            readonly={saving()}
            autoCorrect={false}
            submitBehavior="submit"
            onChange={e => keywords.set(e.value)}
            onSubmit={() => customize(editing(), "keywords", keywords())}
            class={inputBase}
          />
          <If when={editError()}>
            <Text class="text-[12px] text-destructive" accessibilityLiveRegion="polite">{editError()}</Text>
          </If>
          <View class="flex-row justify-end gap-2 pt-1">
            <Control id="emoji-cancel" label="Cancel" press={closeEditor} disabled={saving()} />
            <Control id="emoji-save" label="Save" press={() => customize(editing(), "keywords", keywords())} selected disabled={saving()} />
          </View>
        </Dialog>
      </If>
    </View>
  );
}
