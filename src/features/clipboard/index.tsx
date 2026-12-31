import { Image, Text, View, cleanup, computed, effect, keymap, resource, signal } from "nsh";
import { AlertDialog, Command, type CommandItem, type CommandRef } from "nsh/base";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { capabilities } from "../../state/profile";
import {
  ActionPanel,
  BackButton,
  ClearSearch,
  Control,
  Dropdown,
  HelpButton,
  Icon,
  LensStrip,
  Toast,
  type LensId,
} from "../../ui";
import { focusOnPaletteOpen } from "../../ui/paletteFocus";
import {
  LENS_HEIGHT,
  SEARCH_HEIGHT,
  compactRow,
  searchBar,
  searchText,
  sectionHeader,
} from "../../ui/tokens";
import { ClipboardEditor } from "./ClipboardEditor";
import { ClipboardPreview } from "./ClipboardPreview";
import { ClipboardSetup } from "./ClipboardSetup";
import {
  CLIPBOARD_SHORTCUTS,
  FILTER_OPTIONS,
  KINDS,
  RANGES,
  entryGroup,
  entryLabel,
  filterAction,
  hexColor,
  kindIcon,
  refreshAction,
  relativeAge,
  type Draft,
  type Entry,
  type Status,
} from "./types";

let cachedStatus: Status | undefined;
let cachedEntries: Entry[] | undefined;
const clipboardRevision = signal(0);

/** Invalidate module-level clipboard caches when the kernel emits a `"copied"` event. */
export function invalidateClipboardCache(): void {
  cachedEntries = undefined;
  clipboardRevision.update(n => n + 1);
}

function ClipboardRowLeading(p: {
  id: string;
  kind: string;
  missing: boolean;
  pinned: boolean;
  swatch: string | null;
  thumb: string | null;
  onThumbError: () => void;
}) {
  const mode = computed<"swatch" | "thumb" | "icon">(() =>
    p.swatch ? "swatch" : p.thumb ? "thumb" : "icon",
  );
  return (
    <>
      <If when={mode() === "swatch" ? p.swatch : null}>
        {color => (
          <View
            testID={`history-kind-${p.id}`}
            accessibilityLabel="Color kind swatch"
            class="size-3.5 rounded-[4px] border border-border"
            style={{ backgroundColor: color() }}
          />
        )}
      </If>
      <If when={mode() === "thumb" ? p.thumb : null}>
        {src => (
          <Image
            testID={`history-kind-${p.id}`}
            src={src()}
            accessibilityLabel="Image thumbnail"
            class="size-4 rounded-[4px] border border-divider"
            style={{ objectFit: "cover" }}
            onError={p.onThumbError}
          />
        )}
      </If>
      <If when={mode() === "icon"}>
        <Icon
          name={kindIcon(p.kind)}
          size={14}
          tone={p.missing ? "destructive" : p.pinned ? "primary" : "secondary"}
          testID={`history-kind-${p.id}`}
          accessibilityLabel={`${p.kind} kind icon`}
        />
      </If>
    </>
  );
}

export function History(p: {
  back: () => void; settings: () => void; selectLens?: (lens: LensId) => void;
  hide: () => void; show: () => void;
}) {
  let field: CommandRef | undefined;
  let fromActions = false;
  let busy = false;
  let disposed = false;
  cleanup(() => { disposed = true; });

  const query = signal("");
  const kind = signal("");
  const highlight = signal<string | null>(null);
  const panel = signal<"actions" | "filter" | "range" | null>(null);
  const draft = signal<Draft | null>(null);
  const confirming = signal(false);
  const message = signal<{ text: string; id?: number; error?: boolean }>();
  const failedThumbs = signal<Record<string, boolean>>({});
  const prompted = signal(false);
  const status = resource(async () => {
    const next = await Bip.clipboard("status", 0, "", "") as Status;
    cachedStatus = next;
    if (!next.enabled || !next.consented || !next.always_allowed || !next.running) {
      cachedEntries = undefined;
    }
    return next;
  });
  cleanup(currentWindow().on("focusChange", ({ focused }) => { if (focused) status.refetch(); }));

  // First use and refocus only check metadata. Reading the pasteboard and enabling capture are separate choices.
  const currentStatus = computed(() => (status.error() ? undefined : (status() ?? cachedStatus)));
  const checking = computed(() => !currentStatus() && !status.error());
  const searchParams = computed(() => {
    const s = currentStatus();
    if (status.error() || !s?.enabled || !s.consented || !s.always_allowed || !s.running) return null;
    return { query: query(), kind: kind(), rev: clipboardRevision() };
  });
  focusOnPaletteOpen(() => searchParams() && !panel() && !draft() && !confirming() ? field : undefined);
  const entries = resource(searchParams, async search => {
    const rows = await Bip.clipboard("search", 0, search.query, search.kind) as Entry[];
    if (!search.query && !search.kind) cachedEntries = rows;
    return { search, rows };
  });
  const rows = computed(() => {
    if (!searchParams()) return [];
    const result = entries();
    if (result && result.search.query === query() && result.search.kind === kind() && !entries.error()) {
      return result.rows;
    }
    return !query() && !kind() && !entries.error() && cachedEntries ? cachedEntries : [];
  });
  const rowMap = computed(() => {
    const map = new Map<string, Entry>();
    for (const row of rows()) map.set(String(row.id), row);
    return map;
  });
  const selected = computed(() => rows().find(row => String(row.id) === highlight()) ?? rows()[0]);
  const primary = computed(() => {
    if (status.error()) return refreshAction;
    const s = currentStatus();
    if (!s) return;
    if (!s.always_allowed) {
      return prompted()
        ? { id: "permissions", label: `Open ${capabilities().settingsAppName}` }
        : { id: "request", label: "Allow One Clipboard Read" };
    }
    if (!searchParams()) return { id: "enable", label: "Enable History" };
    if (selected() && !selected().missing) return { id: "paste", label: "Paste" };
  });
  const choices = computed(() => {
    const items: CommandItem[] = [];
    const first = primary();
    if (first) items.push({ ...first, shortcut: "enter" });
    const row = selected();
    if (row) {
      if (!row.missing) {
        items.push(
          { id: "copy", label: "Copy", shortcut: "mod+enter" },
          { id: "keep", label: "Paste and Keep Open", shortcut: "alt+enter" },
        );
      }
      if (row.kind !== "files" && row.kind !== "image") {
        items.push(
          { id: "paste-plain", label: "Paste as Plain Text", shortcut: "ctrl+mod+enter" },
          { id: "edit", label: "Edit Text…" },
        );
      }
      if (!row.missing && row.has_png) items.push({ id: "paste-png", label: "Paste as PNG" });
      if (!row.missing && row.kind === "image" && row.image) {
        items.push({ id: "copy-image-text", label: "Copy Text from Image" });
      }
      const file = row.kind === "image" || row.files.length === 1;
      if (!row.missing && (file || row.kind === "link")) items.push({ id: "open", label: "Open", shortcut: "mod+o" });
      if (!row.missing && file) {
        items.push({ id: "reveal", label: `Show in ${capabilities().fileManagerName}`, shortcut: "shift+mod+o" });
        if (capabilities().supportsQuickLook) {
          items.push({ id: "quick-look", label: "Quick Look", shortcut: "mod+y" });
        }
        items.push({ id: "share", label: "Share…" });
      }
      items.push({ id: "rename", label: "Rename…", shortcut: "mod+e" });
      items.push({ id: row.pinned ? "unpin" : "pin", label: row.pinned ? "Unpin" : "Pin", shortcut: "mod+." });
      items.push({ id: "delete", label: "Delete", shortcut: "ctrl+x" });
    }
    if (searchParams()) {
      items.push(
        filterAction,
        { id: "range", label: "Delete Entries…" },
        { id: "delete-all", label: "Delete All Unpinned…", shortcut: "ctrl+shift+x" },
      );
    }
    if (first !== refreshAction) items.push(refreshAction);
    if (currentStatus()?.consented || currentStatus()?.enabled) items.push({ id: "disable", label: "Disable History" });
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

  const DOUBLE_CLICK_MS = 400;
  let lastClick: { id: string; at: number } | undefined;

  function change(text: string, type = kind()) {
    lastClick = undefined;
    query.set(text);
    kind.set(type);
    highlight.set(null);
    message.set(undefined);
  }

  function select(id: string | null) {
    if (id !== lastClick?.id) lastClick = undefined;
    highlight.set(id);
    if (message()?.id !== undefined && id !== String(message()?.id)) message.set(undefined);
  }

  function onRowSelect(id: string) {
    const now = Date.now();
    if (lastClick?.id === id && now - lastClick.at <= DOUBLE_CLICK_MS) {
      lastClick = undefined;
      select(id);
      field?.highlight(id);
      void run("paste", Number(id));
      return;
    }
    lastClick = { id, at: now };
    select(id);
    field?.highlight(id);
  }

  async function run(action?: string, id = selected()?.id, range = "") {
    if (busy || draft() || !action) return;
    lastClick = undefined;
    if (action === "filter" || action === "range") {
      fromActions = panel() === "actions";
      return panel.set(action);
    }
    close();
    message.set(undefined);
    if (action === "settings") return p.settings();
    if (action === "refresh") return status.refetch();

    let effectiveAction = action;
    let effectiveRange = range;
    const output = [
      "copy", "copy-image-text", "paste", "keep", "paste-plain", "paste-png", "open", "reveal", "quick-look", "share",
    ].includes(effectiveAction);
    const exiting = output && !["keep", "quick-look", "share"].includes(effectiveAction);
    const needsEntry = output || ["pin", "unpin", "delete", "edit", "rename"].includes(effectiveAction);
    const row = rows().find(entry => entry.id === id);
    if (needsEntry && (!row || entries.loading() || (output && row.missing))) return;

    function report(text: string, error = false) {
      if (!needsEntry || selected()?.id === id) message.set({ text, id: needsEntry ? id : undefined, error });
    }

    busy = true;
    let askedConfirm = false;
    try {
      if (row && (effectiveAction === "edit" || effectiveAction === "rename")) {
        const value = effectiveAction === "edit" ? await Bip.clipboard("text", row.id, "", "") as string : row.name;
        if (!disposed && searchParams()) draft.set({ id: row.id, action: effectiveAction, value });
        return;
      }
      const bulk = effectiveAction === "delete-all" || effectiveAction === "delete-range";
      if (bulk || (effectiveAction === "delete" && row?.pinned)) {
        const all = effectiveAction === "delete-all";
        if (!searchParams() || (bulk && !all && !Object.hasOwn(RANGES, effectiveRange))) return;
        askedConfirm = true;
        confirming.set(true);
        const answer = await AlertDialog.show({
          title: !bulk
            ? "Delete this pinned entry?"
            : all
              ? "Delete all unpinned entries?"
              : `Delete entries from the ${RANGES[effectiveRange].toLowerCase()}?`,
          description: bulk
            ? "This permanently deletes unpinned entries across all types, regardless of the current search or filter. Pinned entries are kept."
            : "This can’t be undone.",
          closeOnEscape: true,
          actions: [
            { id: "cancel", label: "Cancel", role: "cancel" },
            { id: "delete", label: "Delete", role: "destructive" },
          ],
        });
        if (disposed || answer.action !== "delete" || !searchParams()) return;
        if (all) effectiveRange = "all";
        if (bulk) effectiveAction = "delete-range";
      }
      if (effectiveAction === "request") {
        await Bip.clipboard("request", 0, "", "");
        if (disposed) return;
        prompted.set(true);
        effectiveAction = "permissions";
      }
      const submitted = query();
      if (exiting) p.hide();
      const result = await Bip.clipboard(
        effectiveAction === "keep" ? "paste" : effectiveAction,
        needsEntry ? id : 0,
        effectiveRange,
        "",
      ) as string;
      if (disposed) return;
      const copied = effectiveAction === "copy" || effectiveAction === "copy-image-text";
      if (exiting && !copied && result) p.show();
      if (output && effectiveAction !== "quick-look" && submitted && query() === submitted && (copied || !result)) {
        change("");
        if (result) message.set({ text: result, error: false });
      } else report(result);
    } catch (e) {
      if (disposed) return;
      if (exiting) p.show();
      report(String(e), true);
    } finally {
      busy = false;
      if (!disposed) {
        confirming.set(false);
        if (askedConfirm && searchParams()) field?.focus();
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
    }
    keymap.bind("enter", () => run(primary()?.id), { when: "always", overFocused: true });
    for (const item of choices()) {
      if (item.shortcut && item.shortcut !== "enter") {
        keymap.bind(item.shortcut, () => run(item.id), { when: "always" });
      }
    }
  });

  const noticeText = computed(() =>
    message()?.text || (status.error() ? String(status.error()) : "") || (entries.error() ? String(entries.error()) : "") || currentStatus()?.warning || "",
  );
  const noticeIsError = computed(() => !!(message()?.error || status.error() || entries.error()));

  return (
    <View class="flex-1">
      <If
        when={searchParams()}
        else={
          <ClipboardSetup
            checking={checking()}
            hasError={!!status.error()}
            status={currentStatus()}
            primary={primary()}
            back={p.back}
            selectLens={p.selectLens}
            onRun={action => void run(action)}
          />
        }
      >
        <View class="flex-1">
          <Command
            ref={ref => { field = ref; }}
            autoFocus
            separator={false}
            testID="history"
            desktop={{ windowDrag: true }}
            accessibilityLabel="Clipboard history"
            searchAccessibilityLabel="Search clipboard"
            placeholder="Search clipboard…"
            class="flex-1"
            filterable={false}
            loading={entries.loading()}
            query={query()}
            onQueryChange={e => change(e.query)}
            searchBarClass={searchBar}
            searchClass={searchText}
            itemClass={compactRow}
            groupClass={sectionHeader}
            listClass="flex-1 w-[44%] px-2 py-1.5 border-r border-divider"
            listStyle={rows().length ? { marginTop: p.selectLens ? LENS_HEIGHT : 0 } : { display: "none" }}
            searchPrefix={
              p.selectLens ? (
                <Icon testID="history-search-icon" accessibilityLabel="Clipboard search icon" name="clipboard" size={16} tone="muted" />
              ) : (
                <View class="flex-row items-center gap-2">
                  <View desktop={{ windowDrag: false }}>
                    <BackButton id="history-back" back={p.back} />
                  </View>
                  <Icon testID="history-search-icon" accessibilityLabel="Clipboard search icon" name="clipboard" size={16} tone="muted" />
                </View>
              )
            }
            searchSuffix={
              <View class="flex-row items-center gap-2" desktop={{ windowDrag: false }}>
                <If when={query()}>
                  <ClearSearch clear={() => { change(""); field?.focus(); }} />
                </If>
                <Dropdown
                  id="history-filter"
                  label="Filter by type"
                  value={kind() || "all"}
                  set={value => change(query(), value === "all" ? "" : value)}
                  options={FILTER_OPTIONS}
                  class="min-w-[104px]"
                />
              </View>
            }
            items={rows().map(row => ({
              id: String(row.id),
              label: entryLabel(row),
              group: entryGroup(row),
              checked: row.pinned,
              keywords: row.missing ? [row.kind, "Unavailable"] : [row.kind],
            }))}
            onHighlightChange={e => select(e.highlighted)}
            onSelect={e => onRowSelect(e.id)}
            onCancel={p.back}
            empty={
              <View class="flex-1 items-center justify-center gap-2.5" style={{ marginTop: p.selectLens ? LENS_HEIGHT : 0 }} desktop={{ windowDrag: false }}>
                <Text class="text-[14px] text-muted-foreground">
                  {entries.error() ? "Couldn’t load history" : query() || kind() ? "No results" : "No copies yet"}
                </Text>
                <If when={entries.error()}>
                  <Control id="history-retry" label={refreshAction.label} press={() => run(refreshAction.id)} />
                </If>
                <If when={!entries.error() && !query() && !kind()}>
                  <Control id="history-manage" label="Clipboard Actions" press={toggle} />
                </If>
              </View>
            }
            renderItem={entry => {
              const row = () => rowMap().get(entry.id);
              const kindName = () => row()?.kind ?? entry.keywords[0] ?? "text";
              const missing = () => !!row()?.missing;
              const swatch = () => (kindName() === "color" ? hexColor(row()?.preview ?? "") : null);
              const thumb = () => (kindName() === "image" && !missing() && !failedThumbs()[entry.id] ? row()?.image ?? null : null);
              return (
                <View testID={`history-${entry.id}`} desktop={{ windowDrag: false }} class="flex-1 flex-row items-center gap-2">
                  <ClipboardRowLeading
                    id={entry.id}
                    kind={kindName()}
                    missing={missing()}
                    pinned={!!entry.checked}
                    swatch={swatch()}
                    thumb={thumb()}
                    onThumbError={() => failedThumbs.update(m => ({ ...m, [entry.id]: true }))}
                  />
                  <Text
                    class="flex-1 line-clamp-1 text-[13px] text-foreground"
                    style={{ textOverflow: kindName() === "files" ? "ellipsis-middle" : "ellipsis" }}
                  >
                    {entry.label}
                  </Text>
                  <If when={entry.checked}>
                    <Icon name="pin" size={12} tone="primary" testID={`history-pin-${entry.id}`} accessibilityLabel="Pinned" />
                  </If>
                  <If
                    when={missing()}
                    else={
                      <If when={row()}>
                        {item => (
                          <Text class="text-[11px] text-muted-foreground tabular-nums">
                            {relativeAge(item().copied_at)}
                          </Text>
                        )}
                      </If>
                    }
                  >
                    <Text class="text-[11px] text-destructive">Missing</Text>
                  </If>
                </View>
              );
            }}
          />

          <If when={p.selectLens}>
            {select => (
              <View
                testID="history-lens-container"
                class="absolute inset-x-0"
                style={{ top: SEARCH_HEIGHT }}
                desktop={{ windowDrag: true }}
              >
                <LensStrip active="clipboard" select={select()} />
              </View>
            )}
          </If>

          <If
            when={selected()}
            else={
              <View class="absolute right-3 bottom-3">
                <HelpButton id="history-help" shortcuts={CLIPBOARD_SHORTCUTS} />
              </View>
            }
          >
            <View
              class="absolute right-0 bottom-0 w-[56%]"
              style={{ top: p.selectLens ? SEARCH_HEIGHT + LENS_HEIGHT : SEARCH_HEIGHT }}
            >
              <Each of={selected() ? [selected()] : []} key={row => row.id}>
                {entry => <ClipboardPreview entry={entry()} onRun={(action, id) => void run(action, id)} onActions={toggle} />}
              </Each>
            </View>
          </If>
        </View>
      </If>

      <If when={noticeText()}>
        {notice => (
          <View testID="history-notice" class="absolute left-3 bottom-3 right-14">
            <Toast
              id="history-toast"
              icon={noticeIsError() ? "alert" : "info"}
              tone={noticeIsError() ? "destructive" : "default"}
              message={notice()}
              onDismiss={message()?.text ? () => message.set(undefined) : undefined}
            />
          </View>
        )}
      </If>

      <If when={panel() === "actions"}>
        <ActionPanel items={choices()} close={close} run={id => void run(id)} />
      </If>
      <If when={panel() === "filter"}>
        <ActionPanel
          items={Object.entries(KINDS).map(([id, name]) => ({
            id: id || "all",
            label: name,
            checked: id === kind(),
          }))}
          close={() => fromActions ? panel.set("actions") : close()}
          run={id => { change(query(), id === "all" ? "" : id); close(); }}
        />
      </If>
      <If when={panel() === "range"}>
        <ActionPanel
          picker="time ranges"
          items={Object.entries(RANGES).map(([id, label]) => ({ id, label }))}
          close={() => fromActions ? panel.set("actions") : close()}
          run={id => void run("delete-range", 0, id)}
        />
      </If>
      <If when={draft()}>
        {entry => <ClipboardEditor draft={entry()} close={saved => { draft.set(null); close(); if (saved) status.refetch(); }} />}
      </If>
    </View>
  );
}
