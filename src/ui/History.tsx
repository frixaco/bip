import { Image, Scroll, Text, View, cleanup, computed, effect, keymap, resource, signal } from "nsh";
import { AlertDialog, Button, Command, Dialog, Input, type CommandItem, type CommandRef } from "nsh/base";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { ActionPanel, Footer } from "./index";
import { Control } from "./Controls";
import { compactRow, searchBar, searchText } from "./tokens";

type Status = {
  enabled: boolean; consented: boolean; always_allowed: boolean; running: boolean;
  warning: string | null; bytes: number;
};
type Entry = {
  id: number; kind: string; preview: string; image: string | null; files: string[];
  name: string; has_png: boolean; missing: boolean; pinned: boolean; copied_at: number;
};
type Draft = { id: number; action: "edit" | "rename"; value: string };

const kinds: Record<string, string> = {
  "": "All Types", text: "Text", link: "Links", email: "Emails", color: "Colors", image: "Images", files: "Files",
};
const ranges: Record<string, string> = {
  "5m": "Last 5 Minutes", "15m": "Last 15 Minutes", "30m": "Last 30 Minutes", "1h": "Last Hour", "24h": "Last 24 Hours",
};
const filter = { id: "filter", label: "Filter by Type…", shortcut: "mod+p" };
const refresh = { id: "refresh", label: "Check Again", shortcut: "mod+r" };

function Back(p: { back: () => void }) {
  return <Button testID="history-back" accessibilityLabel="Back" onPress={p.back}
    class="size-8 items-center justify-center rounded-lg hover:bg-keycap focus-visible:bg-accent">
    <Text class="text-xl text-muted-foreground">←</Text>
  </Button>;
}

function label(entry: Entry) {
  if (entry.name) return entry.name;
  if (entry.kind === "files") return entry.files.length > 1 ? `${entry.files.length} files` : entry.files[0].split("/").at(-1)!;
  if (entry.kind === "image") return `Image · ${new Date(entry.copied_at * 1000).toLocaleTimeString()}`;
  return entry.preview.trim().replace(/\s+/g, " ") || "Whitespace";
}

function Editor(p: { draft: Draft; close: (saved: boolean) => void }) {
  const multiline = p.draft.action === "edit";
  const title = multiline ? "Edit Clipboard Text" : "Rename Clipboard Entry";
  const value = signal(p.draft.value);
  const error = signal("");
  const saving = signal(false);
  let disposed = false;
  cleanup(() => { disposed = true; });
  async function save() {
    if (saving() || (multiline && !value())) return;
    saving.set(true);
    try {
      const result = await Bip.clipboard(p.draft.action, p.draft.id, value(), "") as string;
      if (disposed) return;
      if (result) error.set(result);
      else p.close(true);
    } catch (e) {
      if (!disposed) error.set(String(e));
    } finally {
      if (!disposed) saving.set(false);
    }
  }
  keymap.bind("mod+enter", save, { when: "always" });
  return <Dialog testID="history-editor" accessibilityLabel={title} animation="fade"
    class="m-auto w-[480px] gap-3 rounded-[17px] border border-border bg-popover p-5 shadow-lg"
    backdropClass="bg-transparent" closeOnBackdropPress={false} closeOnEscape={!saving()}
    onOpenChange={e => { if (!e.open) p.close(false); }}>
    <Text class="text-[16px] font-semibold text-foreground">{title}</Text>
    <Text class="text-[13px] text-muted-foreground">
      {multiline ? "Saving changes replaces the original formats with plain text." : "Clear the name to use the original label."}
    </Text>
    <Input testID="history-draft" accessibilityLabel={multiline ? "Clipboard text" : "Entry name"}
      value={value()} onChange={e => { value.set(e.value); error.set(""); }} multiline={multiline} readonly={saving()} autoCorrect={false}
      accessibilityState={{ invalid: !!error() }} submitBehavior={multiline ? "newline" : "submit"}
      onSubmit={() => save()} class={`${multiline ? "h-[130px] py-1" : "h-9"} rounded-lg bg-veil px-3 text-[14px] text-foreground border border-border focus:border-primary caret-primary`} />
    <If when={error()}>
      <Scroll testID="history-edit-error" accessibilityLabel="Save error" class="max-h-10">
        <Text class="text-sm text-destructive" accessibilityLiveRegion="polite">{error()}</Text>
      </Scroll>
    </If>
    <View class="flex-row justify-end gap-2">
      <Control id="history-cancel" label="Cancel" press={() => p.close(false)} disabled={saving()} />
      <Control id="history-save" label={multiline ? `Save  ${keymap.label("mod+enter")}` : "Rename"}
        press={save} selected disabled={saving() || (multiline && !value())} />
    </View>
  </Dialog>;
}

function Preview(p: { entry: Entry; actions: () => void }) {
  const failed = signal<number | null>(null);
  function contents() {
    const { files, preview } = p.entry;
    if (files.length) return files.join("\n");
    if (preview.trim()) return preview;
    return `Whitespace · ${preview.length} ${preview.length === 1 ? "character" : "characters"} in preview`;
  }
  return <View testID="history-preview" class="absolute right-0 top-[60px] bottom-0 w-1/2 border-l border-border p-5 gap-3">
    <Text class="text-xs font-medium text-muted-foreground">
      {`${p.entry.kind}  ·  ${new Date(p.entry.copied_at * 1000).toLocaleString()}`}
    </Text>
    <If when={p.entry.missing}>
      <View class="flex-row items-center gap-2">
        <Text class="flex-1 text-sm text-destructive">File moved, deleted or unavailable</Text>
        <Control id="history-missing-actions" label={`Actions  ${keymap.label("mod+k")}`} press={p.actions} />
      </View>
    </If>
    <If when={p.entry.kind === "image"} else={
      <Scroll class="flex-1" testID="history-content" accessibilityLabel="Clipboard contents">
        <If when={p.entry.kind === "color"}>
          <View class="h-20 mb-3 rounded-xl border border-border" style={{ backgroundColor: p.entry.preview.trim() }} />
        </If>
        <Text class="text-sm text-foreground">{contents()}</Text>
      </Scroll>
    }>
      <If when={p.entry.missing ? null : p.entry.image}>
        {path => <Image src={path()} accessibilityLabel="Copied image" class="flex-1 rounded-lg"
          style={{ objectFit: "contain" }} onError={() => failed.set(p.entry.id)} />}
      </If>
      <If when={failed() === p.entry.id}><Text class="text-sm text-muted-foreground">Preview unavailable</Text></If>
    </If>
  </View>;
}

export function History(p: { back: () => void; hide: () => void; settings: () => void }) {
  let field: CommandRef | undefined;
  let fromActions = false;
  let busy = false, disposed = false;
  cleanup(() => { disposed = true; });
  const query = signal("");
  const kind = signal("");
  const highlight = signal<string | null>(null);
  const panel = signal<"actions" | "filter" | "range" | null>(null);
  const draft = signal<Draft | null>(null);
  const confirming = signal(false);
  const message = signal<{ text: string; id?: number }>();
  const prompted = signal(false);
  const status = resource(() => Bip.clipboard("status", 0, "", "") as Promise<Status>);
  currentWindow().on("focusChange", ({ focused }) => { if (focused) status.refetch(); });

  // First use and refocus only check metadata. Reading the pasteboard and enabling capture are separate choices.
  const searchParams = computed(() => {
    const s = status();
    if (status.error() || !s?.enabled || !s.consented || !s.always_allowed || !s.running) return null;
    return { query: query(), kind: kind() };
  });
  const entries = resource(searchParams, async search => ({
    search, rows: await Bip.clipboard("search", 0, search.query, search.kind) as Entry[],
  }));
  const rows = computed(() => {
    const result = entries();
    return searchParams() && result && result.search.query === query() && result.search.kind === kind() && !entries.error()
      ? result.rows : [];
  });
  const selected = computed(() => rows().find(row => String(row.id) === highlight()) ?? rows()[0]);
  const primary = computed(() => {
    if (status.error()) return refresh;
    const s = status();
    if (!s) return;
    if (!s.always_allowed) return prompted()
      ? { id: "permissions", label: "Open System Settings" }
      : { id: "request", label: "Allow One Clipboard Read" };
    if (!searchParams()) return { id: "enable", label: "Enable History" };
    if (selected() && !selected().missing) return { id: "paste", label: "Paste" };
  });
  const choices = computed(() => {
    const items: CommandItem[] = [];
    const first = primary();
    if (first) items.push({ ...first, shortcut: "enter" });
    const row = selected();
    if (row) {
      if (!row.missing) items.push(
        { id: "copy", label: "Copy", shortcut: "mod+enter" },
        { id: "keep", label: "Paste and Keep Open", shortcut: "alt+enter" },
      );
      if (row.kind !== "files" && row.kind !== "image") items.push(
        { id: "paste-plain", label: "Paste as Plain Text", shortcut: "ctrl+mod+enter" },
        { id: "edit", label: "Edit Text…" },
      );
      if (!row.missing && row.has_png) items.push({ id: "paste-png", label: "Paste as PNG" });
      if (!row.missing && row.kind === "image" && row.image) items.push({ id: "copy-image-text", label: "Copy Text from Image" });
      const file = row.kind === "image" || row.files.length === 1;
      if (!row.missing && (file || row.kind === "link")) items.push({ id: "open", label: "Open", shortcut: "mod+o" });
      if (!row.missing && file) items.push(
        { id: "reveal", label: "Show in Finder", shortcut: "shift+mod+o" },
        { id: "quick-look", label: "Quick Look", shortcut: "mod+y" },
        { id: "share", label: "Share…" },
      );
      items.push({ id: "rename", label: "Rename…", shortcut: "mod+e" });
      items.push({ id: row.pinned ? "unpin" : "pin", label: row.pinned ? "Unpin" : "Pin", shortcut: "mod+." });
      items.push({ id: "delete", label: "Delete", shortcut: "ctrl+x" });
    }
    if (searchParams()) items.push(filter,
      { id: "range", label: "Delete Entries…" },
      { id: "delete-all", label: "Delete All Unpinned…", shortcut: "ctrl+shift+x" },
    );
    if (first !== refresh) items.push(refresh);
    if (status()?.consented || status()?.enabled) items.push({ id: "disable", label: "Disable History" });
    items.push({ id: "settings", label: "Bip Settings…", shortcut: "mod+," });
    return items;
  });

  function close() {
    panel.set(null);
    if (searchParams()) field?.focus();
  }

  function toggle() {
    if (busy || draft()) return;
    if (panel()) close();
    else panel.set("actions");
  }

  function change(text: string, type = kind()) {
    query.set(text);
    kind.set(type);
    highlight.set(null);
    message.set(undefined);
  }

  function select(id: string | null) {
    highlight.set(id);
    if (message()?.id !== undefined && id !== String(message()?.id)) message.set(undefined);
  }

  async function run(action?: string, id = selected()?.id, range = "") {
    if (busy || draft() || !action) return;
    if (action === "filter" || action === "range") {
      fromActions = panel() === "actions";
      return panel.set(action);
    }
    close();
    message.set(undefined);
    if (action === "settings") return p.settings();
    if (action === "refresh") return status.refetch();
    const output = ["copy", "copy-image-text", "paste", "keep", "paste-plain", "paste-png", "open", "reveal", "quick-look", "share"].includes(action);
    const needsEntry = output || ["pin", "unpin", "delete", "edit", "rename"].includes(action);
    const row = rows().find(entry => entry.id === id);
    if (needsEntry && (!row || entries.loading() || (output && row.missing))) return;
    function report(text: string) {
      if (!needsEntry || selected()?.id === id) message.set({ text, id: needsEntry ? id : undefined });
    }
    busy = true;
    try {
      if (row && (action === "edit" || action === "rename")) {
        const value = action === "edit" ? await Bip.clipboard("text", row.id, "", "") as string : row.name;
        if (!disposed && searchParams()) draft.set({ id: row.id, action, value });
        return;
      }
      const bulk = action === "delete-all" || action === "delete-range";
      if (bulk || (action === "delete" && row?.pinned)) {
        const all = action === "delete-all";
        if (!searchParams() || (bulk && !all && !Object.hasOwn(ranges, range))) return;
        confirming.set(true);
        const answer = await AlertDialog.show({
          title: !bulk ? "Delete this pinned entry?" : all ? "Delete all unpinned entries?" : `Delete entries from the ${ranges[range].toLowerCase()}?`,
          description: bulk ? "This permanently deletes unpinned entries across all types, regardless of the current search or filter. Pinned entries are kept." : "This can’t be undone.",
          closeOnEscape: true,
          actions: [{ id: "cancel", label: "Cancel", role: "cancel" }, { id: "delete", label: "Delete", role: "destructive" }],
        });
        if (disposed || answer.action !== "delete" || !searchParams()) return;
        if (all) range = "all";
        if (bulk) action = "delete-range";
      }
      if (action === "request") {
        await Bip.clipboard("request", 0, "", "");
        if (disposed) return;
        prompted.set(true);
        action = "permissions";
      }
      if (action === "copy-image-text") report("Reading text from image…");
      const result = await Bip.clipboard(action === "keep" ? "paste" : action, needsEntry ? id : 0, range, "") as string;
      if (disposed) return;
      report(result);
      if (output && !result && action !== "keep") p.hide();
    } catch (e) {
      if (!disposed) report(String(e));
    } finally {
      busy = false;
      if (!disposed) {
        confirming.set(false);
        if (!output && !draft()) status.refetch();
      }
    }
  }

  effect(() => {
    if (draft() || confirming()) return;
    keymap.bind("mod+k", toggle, { when: "always" });
    if (panel()) return;
    if (!searchParams()) {
      keymap.bind("escape", () => p.back(), { when: "always" });
      keymap.bind("enter", () => run(primary()?.id), { when: "always" });
    }
    for (const item of choices()) {
      if (item.shortcut && item.shortcut !== "enter") keymap.bind(item.shortcut, () => run(item.id), { when: "always" });
    }
  });

  return <View class="flex-1">
    <View class="flex-1">
      <If when={searchParams()} else={
        <View class="flex-1" testID="history-setup">
          <View class={searchBar}>
            <Back back={p.back} />
            <Text class="text-[19px] text-foreground">Clipboard History</Text>
          </View>
          <View class="flex-1 justify-center px-16 gap-3">
            <Text class="text-lg text-center font-semibold text-foreground">
              {status.error() ? "Couldn’t check clipboard access" : !status() ? "Checking access…" : "Clipboard history is off"}
            </Text>
            <If when={status() && !status.error()}>
              <Text class="text-sm text-center text-muted-foreground">
                Once enabled, Bip saves future copies on this Mac, even with the palette closed. History isn’t encrypted. Set a time limit or delete entries yourself.
              </Text>
              <If when={!status()?.always_allowed}>
                <Text class="text-sm text-center text-foreground">
                  {primary()?.id === "request"
                    ? "Allow one clipboard read so macOS lists Bip in System Settings. This copy won’t be saved. Then set Paste from Other Apps to Always Allow."
                    : "To avoid repeated prompts, set Paste from Other Apps to Always Allow for Bip in System Settings."}
                </Text>
              </If>
            </If>
          </View>
        </View>
      }>
        <Command ref={ref => field = ref} autoFocus testID="history" accessibilityLabel="Clipboard history"
          searchAccessibilityLabel="Search clipboard history" placeholder="Search clipboard history…" class="flex-1"
          filterable={false} loading={entries.loading()} query={query()} onQueryChange={e => change(e.query)}
          searchBarClass={searchBar} searchClass={searchText} itemClass={compactRow} listClass="flex-1 w-1/2 px-[9px] py-3"
          searchPrefix={<Back back={p.back} />}
          searchSuffix={<Button testID="history-filter" accessibilityLabel={`Filter by type: ${kinds[kind()]}`} onPress={() => run("filter")}
            class="px-2 h-8 rounded-lg justify-center hover:bg-keycap focus-visible:bg-accent" classList={{ "bg-accent": !!kind() }}>
            <Text class="text-[13px] text-muted-foreground">{`${kinds[kind()]}  ${keymap.label(filter.shortcut)}`}</Text>
          </Button>}
          items={rows().map(row => ({
            id: String(row.id), label: label(row), checked: row.pinned,
            keywords: row.missing ? [row.kind, "Unavailable"] : [row.kind],
          }))}
          onHighlightChange={e => select(e.highlighted)} onSelect={e => run("paste", Number(e.id))} onCancel={p.back}
          empty={<View class="absolute inset-x-0 top-[160px] items-center gap-2">
            <Text class="text-[15px] text-muted-foreground">
              {entries.error() ? "Couldn’t load history" : query() || kind() ? "No results" : "No copies yet"}
            </Text>
            <If when={entries.error()}>
              <Control id="history-retry" label={refresh.label} press={() => run(refresh.id)} />
            </If>
            <If when={!entries.error() && !query() && !kind()}>
              <Button testID="history-manage" accessibilityLabel="Manage history" onPress={toggle}
                class="h-8 px-3 justify-center rounded-lg hover:bg-keycap focus-visible:bg-accent">
                <Text class="text-[13px] text-primary">{`Manage History  ${keymap.label("mod+k")}`}</Text>
              </Button>
            </If>
          </View>}
          renderItem={entry => <View testID={`history-${entry.id}`} class="flex-1 flex-row items-center gap-2">
            <Text class="flex-1 line-clamp-1 text-[15px] font-medium text-foreground"
              style={{ textOverflow: entry.keywords[0] === "files" ? "ellipsis-middle" : "ellipsis" }}>{entry.label}</Text>
            <If when={entry.checked}><Text class="text-xs text-muted-foreground">Pinned</Text></If>
            <If when={entry.keywords[1] || !entry.checked}>
              <Text class={entry.keywords[1] ? "text-xs text-destructive" : "text-xs text-muted-foreground"}>{entry.keywords[1] || entry.keywords[0]}</Text>
            </If>
          </View>} />
        {/* Keep scroll position on refresh, but not when moving to another entry. */}
        <Each of={selected() ? [selected()] : []} key={row => row.id}>
          {entry => <Preview entry={entry()} actions={toggle} />}
        </Each>
      </If>
    </View>
    <If when={message()?.text || status.error() || entries.error() || status()?.warning}>
      {notice => <View class="border-t border-border py-2.5">
        <Scroll testID="history-notice" accessibilityLabel="History message" class="max-h-10" contentClass="px-5">
          <Text class="text-sm text-foreground" accessibilityLiveRegion="polite">{String(notice())}</Text>
        </Scroll>
      </View>}
    </If>
    <Footer primary={primary()?.label} onRun={() => run(primary()?.id)} onActions={toggle}
      message={searchParams() ? `Clipboard History · ${(status()!.bytes / 1048576).toFixed(1)} MB` : "Clipboard History"} />
    <If when={panel() === "actions"}>
      <ActionPanel items={choices()} close={close} run={id => run(id)} />
    </If>
    <If when={panel() === "filter"}>
      <ActionPanel items={Object.entries(kinds).map(([id, name]) => ({
        id: id || "all", label: id === kind() ? `${name}  ✓` : name, checked: id === kind(),
      }))}
        close={() => fromActions ? panel.set("actions") : close()}
        run={id => { change(query(), id === "all" ? "" : id); close(); }} />
    </If>
    <If when={panel() === "range"}>
      <ActionPanel items={Object.entries(ranges).map(([id, label]) => ({ id, label }))}
        close={() => fromActions ? panel.set("actions") : close()}
        run={id => run("delete-range", 0, id)} />
    </If>
    <If when={draft()}>
      {entry => <Editor draft={entry()} close={saved => { draft.set(null); close(); if (saved) status.refetch(); }} />}
    </If>
  </View>;
}
