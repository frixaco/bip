import { Image, Text, View, computed, effect, keymap, linkedSignal, resource, signal, untracked } from "nsh";
import { Button, Command } from "nsh/base";
import { Bip, type ResultRow } from "bip-native";
import { providerResults } from "../features/extensions";
import { cardActions, type CardAction } from "../state/cards";
import { actions } from "../state/commands";
import { isClaimedByGlobalHotkey, suppressConflictingActions } from "../state/hotkeys";
import { capabilities, fileRevision, message, profile, save, widgets } from "../state/profile";
import { installReadyUpdate, readyUpdate } from "../state/updates";
import {
  ActionPanel,
  BackButton,
  Chip,
  ClearSearch,
  Control,
  Dropdown,
  HelpButton,
  ICON_PATHS,
  Icon,
  LENSES,
  LensStrip,
  Toast,
  type CommandRef,
  type DropdownOption,
  type IconName,
  type LensId,
} from "../ui";
import { LENS_HEIGHT, SEARCH_HEIGHT, cardSurface, compactRow, dividerLine, row as resultRow, searchBar, searchText, sectionHeader, unfocusedRow } from "../ui/tokens";
import { Widgets } from "./Widgets";

type Details = { icon?: string; kind: string; size?: number; created?: string; modified?: string };

const PREVIEW_WIDTH = 270; // 36% of 748px (leaves 64% = 478px for wide results list)
const UPDATE_BANNER_HEIGHT = 44;

function matchesUpdateQuery(raw: string): boolean {
  const q = raw.trim().toLowerCase();
  if (q.length < 3) return false;
  return q.includes("update") || q.includes("restart") || q.includes("patch")
    || "update".startsWith(q) || "restart".startsWith(q);
}

function formatUpdateBadge(update: { kind?: string; version: string; build?: number | null }): string {
  if (update.kind === "package" && update.build != null) return `Patch #${update.build}`;
  const v = update.version.trim();
  return v.startsWith("v") ? v : `v${v}`;
}

function fileSize(bytes?: number) {
  if (bytes == null) return;
  if (bytes < 1000) return `${bytes} ${bytes === 1 ? "byte" : "bytes"}`;
  const units = ["KB", "MB", "GB", "TB", "PB", "EB"];
  let size = bytes / 1000, unit = 0;
  while (size >= 999.95 && unit < units.length - 1) { size /= 1000; unit++; }
  return `${Number(size.toFixed(1))} ${units[unit]}`;
}

function scopeName(root: string) {
  const trimmed = root.replace(/[/\\]+$/, "");
  if (trimmed === "~") return "Home";
  return trimmed.split(/[/\\]/).at(-1) || trimmed;
}

function homePrefix(target: string): string | null {
  const match = target.match(/^(\/(?:Users|home|var\/home)\/[^/]+|\/root|[A-Za-z]:\/Users\/[^/]+)(?=\/|$)/);
  return match ? match[1] : null;
}

export function matchesRoot(target: string, root: string) {
  if (root === "all") return true;
  const slashTarget = target.replace(/\\/g, "/");
  const slashRoot = root.replace(/\\/g, "/");
  const normTarget = slashTarget.replace(/\/+$/, "") || (slashTarget.startsWith("/") ? "/" : slashTarget);
  const normRoot = slashRoot.replace(/\/+$/, "") || (slashRoot.startsWith("/") ? "/" : slashRoot);
  if (normRoot === "~" || normRoot.startsWith("~/")) {
    if (normTarget === "~" || normTarget.startsWith("~/")) {
      return normTarget === normRoot || normTarget.startsWith(`${normRoot}/`);
    }
    const home = homePrefix(normTarget);
    if (!home) return false;
    const expanded = normRoot === "~" ? home : `${home}/${normRoot.slice(2)}`;
    return normTarget === expanded || normTarget.startsWith(`${expanded}/`);
  }
  if (normRoot === "/") return normTarget.startsWith("/");
  return normTarget === normRoot || normTarget.startsWith(`${normRoot}/`);
}

export type ScriptIconSpec =
  | { kind: "image"; src: string }
  | { kind: "emoji"; text: string }
  | { kind: "icon"; name: IconName };

const SCRIPT_ICON_ALIASES: Record<string, IconName> = {
  network: "globe",
  internet: "globe",
  web: "globe",
  safari: "globe",
  browser: "globe",
  rocket: "sparkles",
  wand: "sparkles",
  magic: "sparkles",
  star: "star",
  shell: "terminal",
  script: "terminal",
  code: "terminal",
  command: "keyboard",
  shortcut: "keyboard",
  gearshape: "gear",
  cog: "gear",
  settings: "gear",
  wrench: "gear",
  hammer: "gear",
  doc: "file",
  document: "file",
  note: "file",
  directory: "folder",
  bolt: "power",
  flash: "power",
  bell: "alert",
  warning: "alert",
  clock: "refresh",
  timer: "refresh",
  sync: "refresh",
  speaker: "volume",
  audio: "volume",
  music: "volume",
  photo: "image",
  picture: "image",
  camera: "image",
  envelope: "mail",
  email: "mail",
  magnifyingglass: "search",
  find: "search",
  link: "link",
  chain: "link",
  trash: "trash",
  delete: "trash",
  pencil: "edit",
  clip: "clipboard",
  calc: "calculator",
  math: "calculator",
  cup: "coffee",
  awake: "coffee",
  shield: "lock",
  key: "lock",
  questionmark: "help",
  info: "info",
  eye: "eye",
  preview: "eye",
  play: "play",
  run: "play",
  stop: "stop",
  plus: "plus",
  minus: "minus",
  checkmark: "check",
  xmark: "x",
  arrow: "external-link",
  download: "download",
  share: "share",
  square: "grid",
  puzzlepiece: "puzzle",
  paintbrush: "palette",
  color: "palette",
  sun: "sun",
  moon: "moon",
  slider: "sliders",
  pin: "pin",
  number: "hash",
  tag: "hash",
};

const IMAGE_EXT_RE = /\.(png|jpe?g|webp|svg|icns|gif|ico)$/i;

export function resolveScriptIcon(raw?: string | null): ScriptIconSpec | null {
  const icon = raw?.trim();
  if (!icon) return null;
  if (icon.startsWith("data:image/") || icon.startsWith("/") || icon.includes("/") || IMAGE_EXT_RE.test(icon)) {
    return { kind: "image", src: icon };
  }
  if (/[^\x00-\x7F]/.test(icon)) {
    return { kind: "emoji", text: icon };
  }
  const lower = icon.toLowerCase();
  if (lower in ICON_PATHS) {
    return { kind: "icon", name: lower as IconName };
  }
  if (lower in SCRIPT_ICON_ALIASES) {
    return { kind: "icon", name: SCRIPT_ICON_ALIASES[lower] };
  }
  const base = lower.split(/[._-]/)[0];
  if (base in ICON_PATHS) {
    return { kind: "icon", name: base as IconName };
  }
  if (base in SCRIPT_ICON_ALIASES) {
    return { kind: "icon", name: SCRIPT_ICON_ALIASES[base] };
  }
  return { kind: "icon", name: "terminal" };
}

function recentQuery(item: ResultRow) {
  const suffix = ` = ${item.target}`;
  return item.target && item.label.endsWith(suffix)
    ? item.label.slice(0, -suffix.length)
    : item.label;
}

function RowIcon(p: { id: string; kind: string; group: string; icon?: string | null }) {
  const scriptSpec = () => p.group !== "Files" ? resolveScriptIcon(p.icon) : null;
  const image = resource(
    () => {
      if (p.kind === "Application" || p.kind === "System Settings") return p.id;
      const spec = scriptSpec();
      if (spec?.kind === "image" && !spec.src.startsWith("data:")) return p.id;
      return null;
    },
    id => Bip.icon(id),
  );
  const failedImage = linkedSignal(() => { p.id; p.icon; return false; });
  return <>
    <If when={(p.kind === "Application" || p.kind === "System Settings") && image.state() === "ready" ? image() : null}>
      {src => <Image src={src()} class="size-5" />}
    </If>
    <If when={p.group === "Files"}>
      <Icon
        testID={`file-icon-${p.id}`}
        name={p.kind === "Folder" ? "folder" : "file"}
        size={15}
        tone="secondary"
      />
    </If>
    <If when={scriptSpec()}>
      {spec => {
        const value = spec();
        if (value.kind === "emoji") {
          return <Text testID={`script-icon-emoji-${p.id}`} class="w-5 text-center text-[15px]">{value.text}</Text>;
        }
        if (value.kind === "image") {
          const resolvedSrc = () => value.src.startsWith("data:") ? value.src : (image.state() === "ready" ? image() : null);
          return (
            <If
              when={!failedImage() ? resolvedSrc() : null}
              else={<Icon testID={`script-icon-fallback-${p.id}`} name="terminal" size={15} tone="secondary" />}
            >
              {src => (
                <Image
                  testID={`script-icon-image-${p.id}`}
                  src={src()}
                  class="size-5 rounded-[4px]"
                  style={{ objectFit: "contain" }}
                  onError={() => failedImage.set(true)}
                />
              )}
            </If>
          );
        }
        return <Icon testID={`script-icon-name-${p.id}`} name={value.name} size={15} tone="secondary" />;
      }}
    </If>
  </>;
}

function Preview(p: { row: ResultRow; query: string; hidden: boolean; top: number; quickLook: () => void }) {
  const info = resource(() => ({ id: p.row.id, query: p.query, hidden: p.hidden }),
    async key => await Bip.preview(key.id, key.query, key.hidden) as Details);
  const data = () => info.state() === "ready" ? info() : undefined;
  const kindLabel = computed(() => {
    const file = data();
    if (!file) return p.row.kind;
    return !file.kind || file.kind === p.row.kind ? p.row.kind : `${file.kind.toUpperCase()} file`;
  });
  const parentDir = () => {
    const idx = Math.max(p.row.target.lastIndexOf("/"), p.row.target.lastIndexOf("\\"));
    return idx > 0 ? p.row.target.slice(0, idx) : "/";
  };
  return <View
    testID="file-preview"
    style={{ top: p.top, width: PREVIEW_WIDTH }}
    class="absolute right-0 bottom-0 p-3.5 pb-12 border-l border-divider gap-2.5"
  >
    <View class={`flex-1 ${cardSurface} p-3 items-center justify-center gap-2`}>
      <If when={data()?.icon} else={<Icon name={p.row.kind === "Folder" ? "folder" : "file"} size={28} tone="muted" />}>
        {src => <Image src={src()} class="size-10" />}
      </If>
      <If when={info.loading()}><Text class="text-[11px] text-muted-foreground">Loading preview…</Text></If>
      <Text style={{ numberOfLines: 2, textOverflow: "ellipsis-middle" }}
        class="text-[13px] font-medium text-foreground text-center">{p.row.label}</Text>
      <Text style={{ userSelect: "text", numberOfLines: 1, textOverflow: "ellipsis-middle" }}
        class="text-[11px] text-muted-foreground text-center">{parentDir()}</Text>
      <If when={fileSize(data()?.size)}>
        {sz => <Text class="text-[11px] tabular-nums text-muted-foreground">{sz()}</Text>}
      </If>
      <If when={info.error()}>
        <Text class="text-[11px] text-destructive line-clamp-2 text-center">Preview unavailable</Text>
        <Control id="retry-preview" label="Try Again" press={() => info.refetch()} />
      </If>
    </View>
    <View class="gap-1.5">
      <View class="flex-row items-center justify-between gap-2">
        <Text class="text-[12px] text-muted-foreground">Kind</Text>
        <Text class="max-w-[168px] text-[12px] text-foreground line-clamp-1" style={{ userSelect: "text" }}>
          {kindLabel()}
        </Text>
      </View>
      <If when={data()?.modified}>
        {modified => <>
          <View class={dividerLine} />
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[12px] text-muted-foreground">Modified</Text>
            <Text class="max-w-[168px] text-[12px] tabular-nums text-foreground line-clamp-1" style={{ userSelect: "text" }}>
              {modified()}
            </Text>
          </View>
        </>}
      </If>
    </View>
    <If when={capabilities().supportsQuickLook}>
      <Button
        testID="file-quick-look"
        accessibilityLabel="Quick Look"
        onPress={p.quickLook}
        class="h-8 rounded-[8px] border border-border bg-secondary hover:bg-accent focus-visible:bg-accent flex-row items-center justify-center gap-1.5"
      >
        <Icon name="eye" size={14} tone="foreground" />
        <Text class="text-[12px] font-medium text-foreground">Quick Look</Text>
      </Button>
    </If>
  </View>;
}

export function Search(p: {
  page: string; query: string; revision: number; hidden: boolean; visible: boolean; error: string;
  toggleHidden: () => void;
  selectLens: (lens: LensId) => void;
  set: (s: string) => void; fail: (s: string) => void; back: () => void; hide: () => void;
  settings: (section: string) => void; run: (item?: ResultRow, action?: string, args?: string[]) => void;
}) {
  let field: CommandRef | undefined;
  const highlight = linkedSignal<string | null>(() => { p.page; p.revision; return null; });
  const panel = linkedSignal<boolean>(() => { p.page; p.revision; return false; });
  const handlers = linkedSignal<{ row: ResultRow; apps: { id: string; label: string }[] } | undefined>(() => {
    p.page; p.revision;
    return undefined;
  });
  const scope = linkedSignal<string>(() => {
    p.page; p.revision;
    profile()?.values.files?.roots;
    return "all";
  });
  let opening: object | undefined;
  const card = linkedSignal<number>(() => { p.page; p.revision; return -1; });
  const browse = () => p.page === "files.search";
  const history = () => p.page === "calc.history";
  const web = () => p.page === "web.search";
  const home = () => !p.page && !p.query;
  const showLenses = () => home() || browse();
  const activeLens = (): LensId => browse() ? "files" : "all";
  const hiddenCards = () => !!profile()?.values.launcher?.widgets_hidden;
  const cards = computed(() => home() && !hiddenCards() ? widgets() : []);
  const active = computed(() => p.visible && !panel() && cards().length > 0);

  const scopeOptions = computed<DropdownOption[]>(() => {
    const roots = profile()?.values.files?.roots ?? [];
    if (roots.length <= 1) {
      return [{ value: "all", label: `In: ${roots[0] ? scopeName(roots[0]) : "Home"}` }];
    }
    return [
      { value: "all", label: "In: All folders" },
      ...roots.map(root => ({ value: root, label: `In: ${scopeName(root)}` })),
    ];
  });

  const catalog = computed(() => {
    p.revision;
    if (!profile() || browse() || history()) return [];
    return Bip.search(web() ? `web ${p.query}` : p.query);
  });
  const phrase = computed(() => {
    const row = catalog()[0];
    if (!p.visible || row?.id !== "translating") return null;
    return { query: p.query, text: row.target, language: row.kind };
  }, { equals: (a, b) => a === b || (!!a && !!b && a.text === b.text && a.language === b.language) });
  const translation = resource(phrase, async key => ({
    key, rows: await Bip.request({ method: "search", query: key.query }) as ResultRow[],
  }));
  const missingRate = (row?: ResultRow) => row?.id === "error" && row.label === "Exchange rate unavailable";
  const rateQuery = computed(() => missingRate(catalog()[0]) ? p.query.trim() : null);
  // Every currency uses the same table, even as the user changes the query.
  let download: Promise<void> | undefined;
  const rates = resource(rateQuery, () => download ??= Bip.rates(false).finally(() => { download = undefined; }));
  const matches = computed<ResultRow[]>(() => {
    const key = phrase();
    if (key) {
      const result = translation();
      if (translation.state() === "errored") return [{ ...catalog()[0], id: "error", label: String(translation.error()) }];
      return result?.key === key ? result.rows : catalog();
    }
    const query = rateQuery();
    if (!query) return catalog();
    // A missing rate requests a download. Only a second search can confirm the error.
    const state = rates.state();
    if (state === "ready" || state === "errored") return Bip.search(query);
    return [{ id: "refresh", label: "Updating exchange rates…", kind: "", group: "Calculator", actions: [], target: "" }];
  });
  const rateError = () => rates.state() === "errored" && missingRate(matches()[0]) && rates.error();
  const isCalcHero = computed(() => !p.page && (matches()[0]?.id === "calc" || matches()[0]?.id === "translate"));
  const recentCalcs = resource(
    () => (isCalcHero() && matches()[0]?.id === "calc" ? p.revision + 1 : null),
    () => Bip.calculations(""),
  );
  const recentList = () => recentCalcs.state() === "ready" ? (recentCalcs() ?? []) : [];

  const request = computed(() => {
    const state = profile();
    if (!state) return null;
    const text = p.query.trim();
    const group = matches()[0]?.group;
    if (!history() && !(state.files && (browse() || (!web() && Array.from(text).length >= 3 && (!group || group === "Results"))))) return null;
    return { text, history: history(), browse: browse(), hidden: p.hidden, revision: p.revision, files: JSON.stringify(state.values.files) };
  }, { equals: (a, b) => a === b || (!!a && !!b && a.text === b.text && a.history === b.history &&
    a.browse === b.browse && a.hidden === b.hidden && a.revision === b.revision && a.files === b.files) });
  const response = resource(request, async key => ({ key, hits: key.history ? await Bip.calculations(key.text)
    : await Bip.files(key.text, key.browse, key.hidden) }));
  effect(() => {
    const version = fileRevision();
    if (p.visible && version) untracked(() => {
      const key = request();
      if (key && !key.history) response.refetch();
    });
  });
  const suggestions = providerResults(() => {
    const group = matches()[0]?.group;
    return p.visible && !p.page && (!group || group === "Results") ? p.query.trim() : "";
  });
  const rows = computed(() => {
    const result = response();
    let hits = result && result.key === request() ? result.hits : [];
    if (browse() && scope() !== "all") {
      hits = hits.filter(hit => matchesRoot(hit.target, scope()));
    }
    return matches().concat(hits, suggestions());
  });
  const rowMap = computed(() => new Map(rows().map(item => [item.id, item])));
  const selected = computed(() => rows().find(r => r.id === highlight()) ?? rows()[0]);
  let controls: (id: string) => CardAction[];
  const widget = computed(() => cards().flat()[card()] ? cardActions(cards(), card(), card.set,
    controls, () => p.settings("widgets")) : undefined);
  const choices = computed(() => {
    const items = widget();
    if (items) return items;
    const list = actions(selected()?.actions ?? []).map(a => {
      if (selected()?.id === "translate") return { ...a, label: a.label.replace("Answer", "Translation") };
      if (a.id === "hidden" && p.hidden) return { ...a, label: "Hide Hidden Files" };
      if (selected()?.kind === "Quicklink" && (a.id === "favorite" || a.id === "unfavorite")) {
        return { ...a, label: a.id === "favorite" ? "Pin to Favorites" : "Unpin from Favorites", shortcut: "mod+." };
      }
      return a;
    });
    if (home() && hiddenCards() && widgets().length) {
      list.splice(1, 0, { id: "show-widgets", label: "Show All Widgets", shortcut: undefined });
    }
    return suppressConflictingActions(list);
  });
  function close() { opening = undefined; handlers.set(undefined); panel.set(false); field?.focus(); }
  function change(query: string) {
    p.set(query);
    highlight.set(null);
    card.set(-1);
    p.fail("");
  }
  async function run(row?: ResultRow, action?: string) {
    if (action === "show-widgets") {
      close();
      return save("launcher", "widgets_hidden", false);
    }
    const items = widget();
    if (items) {
      close();
      return (action ? items.find(a => a.id === action) : items.find(a => a.id === "open") ?? items[0])?.run();
    }
    if (row && action === "open-with") {
      if (opening) return;
      const request = opening = {};
      panel.set(true);
      try {
        const input = web() ? `web ${p.query}` : p.query;
        const list = await Bip.perform(row.id, input, action, browse(), p.hidden, []) as { apps: {id: string; name: string}[] };
        if (opening !== request || selected()?.id !== row.id) return;
        if (!list.apps.length) { close(); return p.fail("No application can open this item."); }
        handlers.set({ row, apps: list.apps.map(app => ({ id: app.id, label: app.name })) });
      } catch (e) {
        if (opening === request) { close(); p.fail(String(e)); }
      } finally {
        if (opening === request) opening = undefined;
      }
    } else {
      close();
      p.run(row, action);
    }
  }
  function toggle() {
    if (panel()) close();
    else if (choices().length) panel.set(true);
  }
  function cycleLens(step: 1 | -1) {
    const idx = LENSES.findIndex(item => item.id === activeLens());
    const next = LENSES[(idx + step + LENSES.length) % LENSES.length];
    p.selectLens(next.id);
  }
  effect(() => {
    p.page; p.revision;
    opening = undefined;
    untracked(() => {
      const first = rows()[0];
      if (first && !isCalcHero()) field?.highlight(first.id);
      field?.focus();
    });
  });
  keymap.bind("mod+k", toggle, { when: "always" });
  effect(() => {
    if (panel() || handlers()) return;
    keymap.bind("escape", () => {
      if (p.query) change("");
      else p.back();
    }, { when: "notEditing" });
    if (isCalcHero()) {
      keymap.bind("enter", () => run(selected()), { when: "always", overFocused: true });
    }
    if (showLenses() && card() < 0) {
      keymap.bind("tab", () => cycleLens(1), { when: "always", overFocused: true });
      keymap.bind("shift+tab", () => cycleLens(-1), { when: "always", overFocused: true });
    }
    // A dotfile may be the only match, or sit below a selected app.
    if (request() && !history() && !selected()?.actions.includes("hidden") && !isClaimedByGlobalHotkey("shift+mod+.")) {
      keymap.bind("shift+mod+.", p.toggleHidden, { when: "always" });
    }
    if (active() && card() < 0 && selected() === rows()[0]) {
      keymap.bind("up", () => card.set(0), { when: "always", overFocused: true });
    }
    for (const choice of choices().slice(1)) {
      if (choice.shortcut) keymap.bind(choice.shortcut, () => run(selected(), choice.id), { when: "always" });
      if (choice.shortcut === "mod+." && selected()?.kind === "Quicklink" && !isClaimedByGlobalHotkey("mod+f")) {
        keymap.bind("mod+f", () => run(selected(), choice.id), { when: "always" });
      }
    }
  });
  const loading = () => !!request() && response.loading();
  const emptyFiles = () => browse() && !profile()?.files;
  const placeholder = () => browse() ? "Search files and folders…" : history() ? "Search calculations…" : web() ? "Search the web…" : "Search apps, files, or calculate…";
  const pendingUpdate = computed(() => readyUpdate());
  const showUpdateBanner = computed(() => !!pendingUpdate() && !p.page && !isCalcHero() && (home() || matchesUpdateQuery(p.query)));
  const lensHeight = () => showLenses() ? LENS_HEIGHT : 0;
  const updateBannerHeight = () => showUpdateBanner() ? UPDATE_BANNER_HEIGHT : 0;
  const cardHeight = () => cards().length ? cards().length * 84 + 6 : 0;
  const notice = computed(() => {
    if (panel()) return "";
    return String(
      p.error ||
      message() ||
      (request() && response.error()) ||
      rateError() ||
      profile()?.shortcutError ||
      "",
    );
  });
  // Submitting the search field and choosing a row both emit Command.onSelect.
  // Only a pointer over the list should take focus back from the cards.
  function pointAt(y: number) {
    if (y >= SEARCH_HEIGHT + lensHeight() + updateBannerHeight() + cardHeight()) card.set(-1);
  }
  return <>
    <View class="flex-1" onTouchStartCapture={e => pointAt(e.pageY)}>
      <Command
        ref={ref => field = ref}
        autoFocus
        filterable={false}
        separator={false}
        testID="palette"
        desktop={{ windowDrag: true }}
        accessibilityLabel="Bip results"
        searchAccessibilityLabel={placeholder()}
        query={p.query}
        placeholder={placeholder()}
        class="flex-1"
        searchBarClass={searchBar}
        searchClass={searchText}
        listClass="flex-1 px-2 py-1"
        groupClass={sectionHeader}
        onMouseMove={widget() ? e => pointAt(e.pagePosition.y) : undefined}
        itemClass={widget() ? unfocusedRow : !p.query ? compactRow : resultRow}
        searchPrefix={
          browse() ? (
            <Icon testID="files-search-icon" name="folder" size={16} tone="primary" />
          ) : p.page ? (
            <View desktop={{ windowDrag: false }}>
              <BackButton id="back" back={p.back} />
            </View>
          ) : (
            <Icon testID="all-search-icon" name="search" size={16} tone={isCalcHero() ? "primary" : "muted"} />
          )
        }
        searchSuffix={<If when={!panel()}><View class="flex-row items-center gap-2" desktop={{ windowDrag: false }}>
          <If when={p.query}><ClearSearch clear={() => { change(""); field?.focus(); }} /></If>
          <If when={browse() && !emptyFiles()}>
            <Dropdown
              id="file-scope"
              label="Search scope"
              options={scopeOptions()}
              value={scope()}
              set={value => {
                scope.set(value);
                highlight.set(null);
                untracked(() => {
                  const first = rows()[0];
                  if (first) field?.highlight(first.id);
                });
                field?.focus();
              }}
              class="max-w-[144px]"
            />
            <Chip
              id="toggle-hidden"
              icon="eye"
              label={p.hidden ? "Hidden: On" : "Hidden"}
              selected={p.hidden}
              accessibilityLabel={p.hidden ? "Hide hidden files" : "Show hidden files"}
              press={() => { p.toggleHidden(); field?.focus(); }}
            />
          </If>
        </View></If>}
        listStyle={isCalcHero()
          ? { display: "none" }
          : { marginTop: lensHeight() + updateBannerHeight() + cardHeight(), marginRight: browse() && rows().length ? PREVIEW_WIDTH : 0 }}
        loading={!profile() || (!matches().length && loading())}
        items={isCalcHero() ? [] : rows().map(r => ({
          id: r.id,
          label: r.label,
          group: r.group,
          keywords: r.group === "Files" ? [r.kind, r.target.split(/[/\\]/).at(-2) || "/", r.target] : [r.kind],
          checked: r.actions.includes("unfavorite"),
          disabled: !r.actions.length,
        }))}
        renderItem={entry => {
          const item = rowMap().get(entry.id);
          return (
            <View class="flex-1 flex-row items-center gap-2" desktop={{ windowDrag: false }}>
              <RowIcon
                id={entry.id === "translating" ? "translate" : entry.id}
                kind={entry.keywords[0] ?? ""}
                group={entry.group ?? ""}
                icon={item?.icon}
              />
              <If
                when={entry.group === "Files"}
                else={<Text style={{ numberOfLines: 1 }} class="flex-1 text-[14px] text-foreground">{entry.label}</Text>}
              >
                <View class="flex-1">
                  <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="flex-1 text-[14px] text-foreground">
                    {entry.label}
                  </Text>
                  <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="text-[11px] text-muted-foreground">
                    {entry.keywords[1]}
                  </Text>
                </View>
              </If>
              <If when={entry.checked}><Text class="text-[11px] text-muted-foreground">★</Text></If>
              <If when={entry.group !== "Suggestions" && entry.group !== "Favorites" && entry.group !== "Files"}>
                <Text class="max-w-[180px] line-clamp-1 text-[12px] text-muted-foreground">{entry.keywords[0]}</Text>
              </If>
            </View>
          );
        }}
        empty={isCalcHero() ? <View desktop={{ windowDrag: false }} /> : browse() ? <View class="pt-16 items-center gap-2.5" desktop={{ windowDrag: false }}>
          <Text class="text-[14px] text-muted-foreground">{emptyFiles() ? "Choose which folders to search" :
            response.error() ? "Couldn’t search these folders" : "No matching files or folders"}</Text>
          <Control id="choose-folders" label="File Search Settings" press={() => p.settings("files")} />
        </View> : (
          <View class="pt-16 items-center" desktop={{ windowDrag: false }}>
            <Text class="text-[14px] text-muted-foreground">No results</Text>
          </View>
        )}
        onQueryChange={e => change(e.query)}
        onHighlightChange={e => highlight.set(e.highlighted)} onCancel={p.back}
        onSelect={e => run(rows().find(r => r.id === e.id))} />
      <If when={showLenses()}>
        <View testID="palette-lens-container" class="absolute inset-x-0" style={{ top: SEARCH_HEIGHT }} desktop={{ windowDrag: true }}>
          <LensStrip active={activeLens()} select={p.selectLens} />
        </View>
      </If>
      <If when={showUpdateBanner() ? pendingUpdate() : undefined}>
        {update => {
          const badge = () => formatUpdateBadge(update());
          return (
            <View
              class="absolute inset-x-0 px-3 justify-center"
              style={{ top: SEARCH_HEIGHT + lensHeight(), height: UPDATE_BANNER_HEIGHT }}
              desktop={{ windowDrag: false }}
            >
              <Button
                testID="restart-to-update"
                accessibilityLabel={`Restart to Update (${badge()})`}
                onPress={() => {
                  void installReadyUpdate({ force: true }).catch(e => p.fail(String(e)));
                }}
                class="h-9 px-3 rounded-[10px] bg-primary-soft border border-primary-border hover:bg-accent focus-visible:bg-accent flex-row items-center gap-2.5"
              >
                <Icon name="refresh" size={14} tone="primary" />
                <Text class="flex-1 text-[13px] font-medium text-foreground line-clamp-1">
                  Restart to Update
                </Text>
                <Text testID="restart-to-update-badge" class="text-[11px] font-medium text-primary tabular-nums">
                  {badge()}
                </Text>
              </Button>
            </View>
          );
        }}
      </If>
      <If when={isCalcHero() ? matches()[0] : undefined}>
        {answer => (
          <View class="absolute inset-x-0 bottom-0 px-3 pt-3 pb-12 gap-3" style={{ top: SEARCH_HEIGHT }}>
            <Button
              testID="calc-card"
              accessibilityLabel={`${p.query.trim()} equals ${answer().label}`}
              onPress={() => run(answer())}
              class={`${cardSurface} px-5 py-4 flex-row items-center gap-3 hover:bg-accent focus-visible:bg-accent`}
            >
              <View class="flex-1 min-w-0 gap-1">
                <Text class="text-[18px] font-semibold text-foreground line-clamp-1">{p.query.trim()}</Text>
                <If when={answer().id === "translate"}>
                  <Text class="text-[11px] text-muted-foreground">{answer().kind}</Text>
                </If>
              </View>
              <Text class="text-[14px] text-muted-foreground">→</Text>
              <View class="items-end gap-1">
                <Text testID="calc-answer" class="text-[20px] font-semibold tabular-nums text-primary line-clamp-1">
                  {answer().label}
                </Text>
              </View>
            </Button>
            <If when={answer().id === "calc" && recentList().length > 0}>
              <View testID="calc-recent" class={panel() ? "gap-1 mr-[264px]" : "gap-1"}>
                <Text class={sectionHeader}>Recent</Text>
                <Each of={recentList().slice(0, 5)} key={item => item.id}>
                  {item => {
                    const expr = () => recentQuery(item());
                    return (
                      <Button
                        testID={`calc-recent-${item().id}`}
                        accessibilityLabel={`${expr()} equals ${item().target}`}
                        onPress={() => { change(item().target); field?.focus(); }}
                        class="h-9 px-2.5 rounded-[8px] flex-row items-center justify-between gap-3 hover:bg-secondary focus-visible:bg-accent"
                      >
                        <Text class="flex-1 text-[13px] text-foreground line-clamp-1">{expr()}</Text>
                        <Text class="text-[13px] tabular-nums text-muted-foreground line-clamp-1">{item().target}</Text>
                      </Button>
                    );
                  }}
                </Each>
              </View>
            </If>
          </View>
        )}
      </If>
      <If when={browse() ? selected() : undefined}>
        {row => (
          <Preview
            row={row()}
            query={p.query}
            hidden={p.hidden}
            top={SEARCH_HEIGHT + lensHeight()}
            quickLook={() => run(row(), "quick-look")}
          />
        )}
      </If>
      <If when={cards().length > 0}>
        <View class="absolute inset-x-0" style={{ top: SEARCH_HEIGHT + lensHeight() + updateBannerHeight() }}>
          <Widgets rows={cards()} selected={card()} select={card.set} visible={p.visible} active={active()}
            hide={p.hide} settings={() => p.settings("widgets")} error={p.fail} onReady={items => controls = items} />
        </View>
      </If>
      <If when={notice()}>
        {text => (
          <View class="absolute left-3 right-12 bottom-3">
            <Toast id="palette-toast" message={text()} icon="alert" tone="destructive" />
          </View>
        )}
      </If>
      <If when={!panel()}>
        <View class="absolute right-3 bottom-3">
          <HelpButton />
        </View>
      </If>
    </View>
    <If when={panel() && !handlers()}><ActionPanel items={choices()} close={close} run={id => run(selected(), id)} /></If>
    <If when={handlers()}>{menu =>
      <ActionPanel apps items={menu().apps} close={() => handlers.set(undefined)} run={id => {
        const row = menu().row;
        close();
        p.run(row, "open-with", [id]);
      }} />}
    </If>
  </>;
}
