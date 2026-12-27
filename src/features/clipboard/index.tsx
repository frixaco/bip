import { Image, Scroll, Text, View, cleanup, computed, effect, keymap, resource, signal } from "nsh";
import { AlertDialog, Button, Command, Dialog, Input, type CommandItem, type CommandRef } from "nsh/base";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { capabilities } from "../../state/profile";
import {
  ActionPanel,
  BackButton,
  Control,
  Dropdown,
  HelpButton,
  Icon,
  LensStrip,
  Toast,
  type DropdownOption,
  type IconName,
  type LensId,
  type ShortcutHint,
} from "../../ui";
import { frosted } from "../../ui/glass";
import {
  LENS_HEIGHT,
  SEARCH_HEIGHT,
  cardSurface,
  compactRow,
  dialogSurface,
  inputBase,
  searchBar,
  searchText,
  sectionHeader,
} from "../../ui/tokens";

type Status = {
  enabled: boolean;
  consented: boolean;
  always_allowed: boolean;
  running: boolean;
  warning: string | null;
  bytes: number;
};

type Entry = {
  id: number;
  kind: string;
  preview: string;
  image: string | null;
  files: string[];
  name: string;
  has_png: boolean;
  missing: boolean;
  pinned: boolean;
  copied_at: number;
  source?: string | null;
};

type Draft = { id: number; action: "edit" | "rename"; value: string };

const FILTER_OPTIONS: DropdownOption[] = [
  { value: "all", label: "All Types" },
  { value: "text", label: "Text" },
  { value: "link", label: "Links" },
  { value: "email", label: "Emails" },
  { value: "image", label: "Images" },
  { value: "color", label: "Colors" },
  { value: "files", label: "Files" },
];

const KINDS: Record<string, string> = {
  "": "All Types",
  text: "Text",
  link: "Links",
  email: "Emails",
  image: "Images",
  color: "Colors",
  files: "Files",
};

const RANGES: Record<string, string> = {
  "5m": "Last 5 Minutes",
  "15m": "Last 15 Minutes",
  "30m": "Last 30 Minutes",
  "1h": "Last Hour",
  "24h": "Last 24 Hours",
};

const CLIPBOARD_SHORTCUTS: readonly ShortcutHint[] = [
  { label: "Paste entry", keys: "↵" },
  { label: "Copy entry", keys: "⌘↵" },
  { label: "Paste as plain text", keys: "⌃⌘↵" },
  { label: "Paste and keep open", keys: "⌥↵" },
  { label: "Actions menu", keys: "⌘K" },
  { label: "Filter by type", keys: "⌘P" },
  { label: "Pin / Unpin", keys: "⌘." },
  { label: "Delete entry", keys: "⌃X" },
  { label: "Back", keys: "Esc" },
];

const filterAction = { id: "filter", label: "Filter by Type…", shortcut: "mod+p" };
const refreshAction = { id: "refresh", label: "Check Again", shortcut: "mod+r" };

function kindIcon(kind: string): IconName {
  switch (kind) {
    case "files": return "file";
    case "link": return "link";
    case "email": return "mail";
    case "image": return "image";
    case "color": return "palette";
    default: return "clipboard";
  }
}

function entryLabel(entry: Entry): string {
  if (entry.name) return entry.name;
  if (entry.kind === "files") {
    if (entry.files.length > 1) {
      const first = entry.files[0]?.split(/[/\\]/).at(-1) ?? "";
      return `${entry.files.length} Files · ${first}`;
    }
    return entry.files[0]?.split(/[/\\]/).at(-1) || "File";
  }
  if (entry.kind === "image") return `Image · ${formatTime(entry.copied_at)}`;
  return entry.preview.trim().replace(/\s+/g, " ") || "Whitespace";
}

function formatTime(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  return `${hh}:${mm}`;
}

function formatCopied(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  const now = new Date();
  const sameDay = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  const time = formatTime(unixSeconds);
  if (sameDay(date, now)) return `Today, ${time}`;
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (sameDay(date, yesterday)) return `Yesterday, ${time}`;
  return `${date.toLocaleDateString(undefined, { month: "short", day: "numeric" })}, ${time}`;
}

function relativeAge(unixSeconds: number): string {
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - unixSeconds);
  if (diff < 60) return "now";
  if (diff < 3600) return `${Math.floor(diff / 60)}m`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h`;
  if (diff < 604800) return `${Math.floor(diff / 86400)}d`;
  return new Date(unixSeconds * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

function entryGroup(entry: Entry): string {
  if (entry.pinned) return "Pinned";
  const date = new Date(entry.copied_at * 1000);
  const now = new Date();
  if (date.getFullYear() === now.getFullYear() && date.getMonth() === now.getMonth() && date.getDate() === now.getDate()) {
    return "Today";
  }
  return "Earlier";
}

function formatMeta(entry: Entry): string {
  switch (entry.kind) {
    case "files":
      return `${entry.files.length} ${entry.files.length === 1 ? "File" : "Files"}`;
    case "image":
      return entry.has_png ? "Image · PNG" : "Image";
    case "color":
      return "Color";
    case "link":
      return `Link · ${entry.preview.trim().length} chars`;
    case "email":
      return "Email";
    default: {
      const len = entry.preview.length;
      return `Plain Text · ${len} ${len === 1 ? "char" : "chars"}`;
    }
  }
}

const GENERIC_BUNDLE_SEGMENTS = new Set(["app", "client", "desktop", "helper", "macos", "main", "ui"]);

function hexColor(value: string): string | null {
  const trimmed = value.trim();
  if (!trimmed.startsWith("#")) return null;
  const hex = trimmed.slice(1);
  if (![3, 4, 6, 8].includes(hex.length)) return null;
  return /^[0-9a-fA-F]+$/.test(hex) ? trimmed : null;
}

function formatSource(source: string): string {
  const trimmed = source.trim().replace(/\.exe$/i, "");
  if (!trimmed) return "";
  if (!trimmed.includes(".") || /\s/.test(trimmed)) {
    return trimmed === trimmed.toLowerCase() ? trimmed[0].toUpperCase() + trimmed.slice(1) : trimmed;
  }
  const parts = trimmed.split(".").filter(Boolean);
  if (parts.length < 2) return trimmed;
  let pick = parts.at(-1)!;
  if (GENERIC_BUNDLE_SEGMENTS.has(pick.toLowerCase()) && parts.length >= 3) {
    pick = parts.at(-2)!;
  }
  return pick === pick.toLowerCase() ? pick[0].toUpperCase() + pick.slice(1) : pick;
}

function sourceMeta(entry: Entry): string {
  const formatted = entry.source ? formatSource(entry.source) : "";
  if (formatted) return formatted;
  if (entry.kind === "files") return capabilities().fileManagerName;
  return "Clipboard";
}

function Editor(p: { draft: Draft; close: (saved: boolean) => void }) {
  const multiline = p.draft.action === "edit";
  const title = multiline ? "Edit Clipboard Text" : "Rename Entry";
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
  return (
    <Dialog
      testID="history-editor"
      accessibilityLabel={title}
      style={frosted()}
      class={`m-auto w-[440px] ${dialogSurface} p-4 gap-3`}
      backdropClass="bg-blackout/45"
      closeOnBackdropPress={false}
      closeOnEscape={!saving()}
      onOpenChange={e => { if (!e.open) p.close(false); }}
    >
      <Text class="text-[14px] font-medium text-popover-foreground">{title}</Text>
      <Text class="text-[12px] text-secondary-foreground">
        {multiline ? "Saving replaces original formats with plain text." : "Clear the name to restore the original label."}
      </Text>
      <Input
        testID="history-draft"
        accessibilityLabel={multiline ? "Clipboard text" : "Entry name"}
        autoFocus
        value={value()}
        onChange={e => { value.set(e.value); error.set(""); }}
        multiline={multiline}
        readonly={saving()}
        autoCorrect={false}
        accessibilityState={{ invalid: !!error() }}
        submitBehavior={multiline ? "newline" : "submit"}
        onSubmit={() => save()}
        class={`${inputBase} ${multiline ? "h-[120px] py-2" : "h-8"}`}
      />
      <If when={error()}>
        <Scroll testID="history-edit-error" accessibilityLabel="Save error" class="max-h-10">
          <Text class="text-[12px] text-destructive" accessibilityLiveRegion="polite">{error()}</Text>
        </Scroll>
      </If>
      <View class="flex-row justify-end gap-2 pt-1">
        <Control id="history-cancel" label="Cancel" press={() => p.close(false)} disabled={saving()} />
        <Control
          id="history-save"
          label={multiline ? "Save" : "Rename"}
          press={save}
          selected
          disabled={saving() || (multiline && !value())}
        />
      </View>
    </Dialog>
  );
}

function Preview(p: {
  entry: Entry;
  onRun: (action: string, id?: number) => void;
  onActions: () => void;
}) {
  const failed = signal<number | null>(null);
  function contents() {
    const { files, preview } = p.entry;
    if (files.length) return files.join("\n");
    if (preview.trim()) return preview;
    return `Whitespace · ${preview.length} ${preview.length === 1 ? "character" : "characters"}`;
  }

  return (
    <View testID="history-preview" class="flex-1 p-3.5 gap-3">
      <If when={p.entry.missing}>
        <View class="flex-row items-center gap-2 px-3 py-2 rounded-[10px] bg-secondary border border-destructive">
          <Icon name="alert" size={14} tone="destructive" />
          <Text class="flex-1 text-[12px] text-destructive">File moved, deleted or unavailable</Text>
          <Control id="history-missing-actions" label="Actions" press={p.onActions} />
        </View>
      </If>

      <View class={`flex-1 ${cardSurface} p-3.5 overflow-hidden`}>
        <If
          when={p.entry.kind === "image"}
          else={
            <Scroll class="flex-1" testID="history-content" accessibilityLabel="Clipboard contents">
              <If when={p.entry.kind === "color" ? hexColor(p.entry.preview) : null}>
                {color => (
                  <View
                    testID="history-color-swatch"
                    class="h-16 mb-3 rounded-[10px] border border-border"
                    style={{ backgroundColor: color() }}
                  />
                )}
              </If>
              <Text class="text-[13px] text-foreground">{contents()}</Text>
            </Scroll>
          }
        >
          <If
            when={!p.entry.missing && failed() !== p.entry.id ? p.entry.image : null}
            else={
              <View testID="history-image-fallback" class="flex-1 items-center justify-center">
                <Text class="text-[12px] text-muted-foreground">Preview unavailable</Text>
              </View>
            }
          >
            {path => (
              <Image
                src={path()}
                accessibilityLabel="Copied image"
                class="flex-1"
                style={{ objectFit: "contain" }}
                onError={() => failed.set(p.entry.id)}
              />
            )}
          </If>
        </If>
      </View>

      <View testID="history-meta" class="gap-0">
        <View class="flex-row items-center justify-between py-1.5 border-b border-divider">
          <Text class="text-[12px] text-muted-foreground">Source</Text>
          <Text testID="history-meta-source" class="text-[12px] text-foreground line-clamp-1">{sourceMeta(p.entry)}</Text>
        </View>
        <View class="flex-row items-center justify-between py-1.5 border-b border-divider">
          <Text class="text-[12px] text-muted-foreground">Format</Text>
          <Text testID="history-meta-format" class="text-[12px] text-foreground line-clamp-1">{formatMeta(p.entry)}</Text>
        </View>
        <View class="flex-row items-center justify-between py-1.5">
          <Text class="text-[12px] text-muted-foreground">Copied</Text>
          <Text testID="history-meta-copied" class="text-[12px] text-foreground tabular-nums">{formatCopied(p.entry.copied_at)}</Text>
        </View>
      </View>

      <View class="flex-row items-center justify-end gap-2">
        <If when={!p.entry.missing && p.entry.kind === "image" && p.entry.image}>
          <Control id="history-ocr" label="Copy Text" press={() => p.onRun("copy-image-text", p.entry.id)} />
        </If>
        <HelpButton id="history-help" shortcuts={CLIPBOARD_SHORTCUTS} />
      </View>
    </View>
  );
}

let cachedStatus: Status | undefined;
let cachedEntries: Entry[] | undefined;

export function History(p: { back: () => void; hide: () => void; settings: () => void; selectLens?: (lens: LensId) => void }) {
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
    return { query: query(), kind: kind() };
  });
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
        ? { id: "permissions", label: "Open System Settings" }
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
    const output = [
      "copy", "copy-image-text", "paste", "keep", "paste-plain", "paste-png", "open", "reveal", "quick-look", "share",
    ].includes(action);
    const needsEntry = output || ["pin", "unpin", "delete", "edit", "rename"].includes(action);
    const row = rows().find(entry => entry.id === id);
    if (needsEntry && (!row || entries.loading() || (output && row.missing))) return;

    function report(text: string, error = false) {
      if (!needsEntry || selected()?.id === id) message.set({ text, id: needsEntry ? id : undefined, error });
    }

    busy = true;
    let askedConfirm = false;
    try {
      if (row && (action === "edit" || action === "rename")) {
        const value = action === "edit" ? await Bip.clipboard("text", row.id, "", "") as string : row.name;
        if (!disposed && searchParams()) draft.set({ id: row.id, action, value });
        return;
      }
      const bulk = action === "delete-all" || action === "delete-range";
      if (bulk || (action === "delete" && row?.pinned)) {
        const all = action === "delete-all";
        if (!searchParams() || (bulk && !all && !Object.hasOwn(RANGES, range))) return;
        askedConfirm = true;
        confirming.set(true);
        const answer = await AlertDialog.show({
          title: !bulk
            ? "Delete this pinned entry?"
            : all
              ? "Delete all unpinned entries?"
              : `Delete entries from the ${RANGES[range].toLowerCase()}?`,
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
      if (!disposed) report(String(e), true);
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
      keymap.bind("enter", () => run(primary()?.id), { when: "always" });
    }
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
          <View class="flex-1" testID="history-setup">
            <View testID="history-setup-bar" class={searchBar} desktop={{ windowDrag: true }}>
              <If when={!p.selectLens}>
                <View desktop={{ windowDrag: false }}>
                  <BackButton id="history-back" back={p.back} />
                </View>
              </If>
              <Icon
                testID="history-setup-icon"
                name={checking() && p.selectLens ? "search" : "clipboard"}
                size={16}
                tone="muted"
              />
              <Text
                testID="history-setup-title"
                class={`flex-1 text-[16px] ${checking() && p.selectLens ? "text-muted-foreground" : "font-medium text-foreground"}`}
              >
                {checking() && p.selectLens ? "Search clipboard…" : "Clipboard History"}
              </Text>
            </View>
            <If when={p.selectLens}>
              {select => (
                <View testID="history-lens-container" desktop={{ windowDrag: true }}>
                  <LensStrip active="clipboard" select={select()} />
                </View>
              )}
            </If>
            <If when={!checking() || !p.selectLens} else={<View class="flex-1" />}>
              <View class="flex-1 items-center justify-center px-10">
                <View class={`w-full max-w-[440px] ${cardSurface} p-6 items-center gap-3`}>
                  <Icon name="clipboard" size={24} tone="muted" />
                  <Text class="text-[16px] text-center font-medium text-foreground">
                    {status.error() ? "Couldn’t check clipboard access" : !currentStatus() ? "Checking access…" : "Clipboard history is off"}
                  </Text>
                  <If when={currentStatus() && !status.error()}>
                    <Text class="text-[12px] text-center text-secondary-foreground">
                      Once enabled, Bip saves future copies locally, even when the palette is closed. History isn’t encrypted.
                    </Text>
                    <If when={!currentStatus()?.always_allowed}>
                      <Text class="text-[12px] text-center text-foreground">
                        {primary()?.id === "request"
                          ? "Allow one clipboard read so System Settings lists Bip, then set Paste from Other Apps to Always Allow."
                          : "Set Paste from Other Apps to Always Allow for Bip in System Settings."}
                      </Text>
                    </If>
                  </If>
                  <If when={primary()}>
                    {action => (
                      <View class="pt-1">
                        <Control id="history-setup-action" label={action().label} selected press={() => run(action().id)} />
                      </View>
                    )}
                  </If>
                </View>
              </View>
            </If>
            <View class="px-4 pb-3 flex-row justify-end">
              <HelpButton id="history-help" shortcuts={CLIPBOARD_SHORTCUTS} />
            </View>
          </View>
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
            listStyle={p.selectLens ? { marginTop: LENS_HEIGHT } : undefined}
            searchPrefix={
              p.selectLens ? (
                <Icon testID="history-search-icon" name="clipboard" size={16} tone="muted" />
              ) : (
                <View class="flex-row items-center gap-2">
                  <View desktop={{ windowDrag: false }}>
                    <BackButton id="history-back" back={p.back} />
                  </View>
                  <Icon testID="history-search-icon" name="clipboard" size={16} tone="muted" />
                </View>
              )
            }
            searchSuffix={
              <View desktop={{ windowDrag: false }}>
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
            onSelect={e => run("paste", Number(e.id))}
            onCancel={p.back}
            empty={
              <View class="pt-16 items-center gap-2" desktop={{ windowDrag: false }}>
                <Text class="text-[13px] text-muted-foreground">
                  {entries.error() ? "Couldn’t load history" : query() || kind() ? "No results" : "No copies yet"}
                </Text>
                <If when={entries.error()}>
                  <Control id="history-retry" label={refreshAction.label} press={() => run(refreshAction.id)} />
                </If>
                <If when={!entries.error() && !query() && !kind()}>
                  <Control id="history-manage" label="Manage" press={toggle} />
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
                  <If
                    when={swatch()}
                    else={
                      <If
                        when={thumb()}
                        else={
                          <Icon
                            name={kindIcon(kindName())}
                            size={14}
                            tone={missing() ? "destructive" : entry.checked ? "primary" : "secondary"}
                            testID={`history-kind-${entry.id}`}
                          />
                        }
                      >
                        {src => (
                          <Image
                            testID={`history-kind-${entry.id}`}
                            src={src()}
                            accessibilityLabel="Image thumbnail"
                            class="size-4 rounded-[4px] border border-divider"
                            style={{ objectFit: "cover" }}
                            onError={() => failedThumbs.update(m => ({ ...m, [entry.id]: true }))}
                          />
                        )}
                      </If>
                    }
                  >
                    {color => (
                      <View
                        testID={`history-kind-${entry.id}`}
                        class="size-3.5 rounded-[4px] border border-border"
                        style={{ backgroundColor: color() }}
                      />
                    )}
                  </If>
                  <Text
                    class="flex-1 line-clamp-1 text-[13px] text-foreground"
                    style={{ textOverflow: kindName() === "files" ? "ellipsis-middle" : "ellipsis" }}
                  >
                    {entry.label}
                  </Text>
                  <If when={entry.checked}>
                    <Icon name="pin" size={12} tone="primary" testID={`history-pin-${entry.id}`} />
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

          <View
            class="absolute right-0 bottom-0 w-[56%]"
            style={{ top: p.selectLens ? SEARCH_HEIGHT + LENS_HEIGHT : SEARCH_HEIGHT }}
          >
            <If
              when={selected()}
              else={
                <View class="flex-1 p-3.5 justify-end items-end">
                  <HelpButton id="history-help" shortcuts={CLIPBOARD_SHORTCUTS} />
                </View>
              }
            >
              <Each of={selected() ? [selected()] : []} key={row => row.id}>
                {entry => <Preview entry={entry()} onRun={(action, id) => void run(action, id)} onActions={toggle} />}
              </Each>
            </If>
          </View>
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
          items={Object.entries(RANGES).map(([id, label]) => ({ id, label }))}
          close={() => fromActions ? panel.set("actions") : close()}
          run={id => void run("delete-range", 0, id)}
        />
      </If>
      <If when={draft()}>
        {entry => <Editor draft={entry()} close={saved => { draft.set(null); close(); if (saved) status.refetch(); }} />}
      </If>
    </View>
  );
}
