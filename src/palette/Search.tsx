import { Scroll, Text, View, computed, effect, keymap, linkedSignal, resource, untracked } from "nsh";
import { Button, Command } from "nsh/base";
import { Bip, type ResultRow } from "bip-native";
import { providerResults } from "../features/extensions";
import { cardActions, type CardAction } from "../state/cards";
import { actions } from "../state/commands";
import { isClaimedByGlobalHotkey, suppressConflictingActions } from "../state/hotkeys";
import { fileRevision, message, profile, save, widgets } from "../state/profile";
import { installReadyUpdate, readyUpdate } from "../state/updates";
import {
  ActionPanel,
  BackButton,
  Chip,
  ClearSearch,
  Control,
  Dropdown,
  HelpButton,
  Icon,
  LENSES,
  LensStrip,
  Toast,
  type CommandRef,
  type DropdownOption,
  type LensId,
} from "../ui";
import { focusOnPaletteOpen } from "../ui/paletteFocus";
import {
  LENS_HEIGHT,
  SEARCH_HEIGHT,
  cardSurface,
  compactRow,
  row as resultRow,
  searchBar,
  searchText,
  sectionHeader,
  unfocusedRow,
} from "../ui/tokens";
import {
  formatUpdateBadge,
  matchesRoot,
  matchesUpdateQuery,
  recentQuery,
  resolveScriptIcon,
  scopeName,
  type ScriptIconSpec,
} from "./fileUtils";
import { FilePreview, PREVIEW_WIDTH, RowIcon } from "./RowIcon";
import { Widgets } from "./Widgets";

export { matchesRoot, resolveScriptIcon, type ScriptIconSpec };

const UPDATE_BANNER_HEIGHT = 44;

export function Search(p: {
  page: string; query: string; revision: number; hidden: boolean; visible: boolean; error: string;
  toggleHidden: () => void;
  selectLens: (lens: LensId) => void;
  set: (s: string) => void; fail: (s: string) => void; back: () => void;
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
  const onlyCommands = computed(() => matches().every(item => item.kind === "Command"));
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
    opening = undefined;
    if (panel() || handlers()) {
      handlers.set(undefined);
      panel.set(false);
    }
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
      const req = opening = {};
      panel.set(true);
      try {
        const input = web() ? `web ${p.query}` : p.query;
        const list = await Bip.perform(row.id, input, action, browse(), p.hidden, []) as { apps: { id: string; name: string }[] };
        if (opening !== req || selected()?.id !== row.id) return;
        if (!list.apps.length) { close(); return p.fail("No application can open this item."); }
        handlers.set({ row, apps: list.apps.map(app => ({ id: app.id, label: app.name })) });
      } catch (e) {
        if (opening === req) { close(); p.fail(String(e)); }
      } finally {
        if (opening === req) opening = undefined;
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
  focusOnPaletteOpen(() => panel() ? undefined : field);
  effect(() => {
    p.page; p.revision;
    opening = undefined;
    untracked(() => {
      const first = rows()[0];
      if (first) field?.highlight(first.id);
      field?.focus();
    });
  });

  // Stable keymap bindings: read current `selected()`/`choices()` inside handlers
  // so moving highlight between rows never triggers a keymap teardown/rebind storm.
  const modalClosed = computed(() => !panel() && !handlers());
  const canCycleLens = computed(() => modalClosed() && showLenses() && card() < 0);
  const canToggleHidden = computed(() =>
    modalClosed() && !!request() && !history() && !selected()?.actions.includes("hidden") && !isClaimedByGlobalHotkey("shift+mod+."),
  );
  const canJumpToCards = computed(() => modalClosed() && active() && card() < 0 && selected() === rows()[0]);
  const actionShortcutKeys = computed<string[]>(() => {
    if (!modalClosed()) return [];
    const strokes: string[] = [];
    const seen = new Set<string>();
    for (const choice of choices().slice(1)) {
      if (choice.shortcut && !seen.has(choice.shortcut)) {
        seen.add(choice.shortcut);
        strokes.push(choice.shortcut);
      }
      if (choice.shortcut === "mod+." && selected()?.kind === "Quicklink" && !isClaimedByGlobalHotkey("mod+f") && !seen.has("mod+f")) {
        seen.add("mod+f");
        strokes.push("mod+f");
      }
    }
    return strokes;
  }, { equals: (a, b) => a.length === b.length && a.every((v, i) => v === b[i]) });

  keymap.bind("mod+k", toggle, { when: "always" });
  effect(() => {
    if (!modalClosed()) return;
    keymap.bind("escape", () => {
      if (p.query) change("");
      else p.back();
    }, { when: "notEditing" });
  });
  effect(() => {
    if (!canCycleLens()) return;
    keymap.bind("tab", () => cycleLens(1), { when: "always", overFocused: true });
    keymap.bind("shift+tab", () => cycleLens(-1), { when: "always", overFocused: true });
  });
  effect(() => {
    if (!canToggleHidden()) return;
    keymap.bind("shift+mod+.", p.toggleHidden, { when: "always" });
  });
  effect(() => {
    if (!canJumpToCards()) return;
    keymap.bind("up", () => card.set(0), { when: "always", overFocused: true });
  });
  effect(() => {
    const strokes = actionShortcutKeys();
    for (const stroke of strokes) {
      keymap.bind(stroke, () => {
        const list = choices().slice(1);
        const match = list.find(c => c.shortcut === stroke)
          ?? (stroke === "mod+f" && selected()?.kind === "Quicklink" ? list.find(c => c.shortcut === "mod+.") : undefined);
        if (match) void run(selected(), match.id);
      }, { when: "always" });
    }
  });

  const loading = () => !!request() && response.loading();
  const emptyFiles = () => browse() && !profile()?.files;
  const placeholder = () => browse() ? "Search files and folders…" : history() ? "Search calculations…" : web() ? "Search the web…" : "Search apps, files, or calculate…";
  const pendingUpdate = computed(() => readyUpdate());
  const showUpdateBanner = computed(() => !!pendingUpdate() && !p.page && !isCalcHero() && (home() || matchesUpdateQuery(p.query)));
  const lensHeight = () => showLenses() ? LENS_HEIGHT : 0;
  const updateBannerHeight = () => showUpdateBanner() ? UPDATE_BANNER_HEIGHT : 0;
  const listOffset = () => lensHeight() + updateBannerHeight() + (cards().length ? cards().length * 84 + 6 : 0);
  const notice = computed(() => {
    if (panel()) return "";
    return String(
      p.error
      || message()
      || (request() && response.error())
      || rateError()
      || profile()?.shortcutError
      || "",
    );
  });
  // Submitting the search field and choosing a row both emit Command.onSelect.
  // Only a pointer over the list should take focus back from the cards.
  function pointAt(y: number) {
    if (y >= SEARCH_HEIGHT + listOffset()) card.set(-1);
  }
  return <>
    <View class="flex-1" onTouchStartCapture={e => pointAt(e.pageY)}>
      <Command
        ref={ref => { field = ref; }}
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
        itemClass={widget() ? unfocusedRow : p.query || browse() ? resultRow : compactRow}
        searchPrefix={
          browse() ? (
            <Icon testID="files-search-icon" accessibilityLabel="Files search icon" name="folder" size={16} tone="muted" />
          ) : p.page ? (
            <View desktop={{ windowDrag: false }}>
              <BackButton id="back" back={p.back} />
            </View>
          ) : (
            <Icon testID="all-search-icon" accessibilityLabel="Search icon" name="search" size={16} tone="muted" />
          )
        }
        searchSuffix={<If when={!panel()}><View class="flex-row items-center gap-2" desktop={{ windowDrag: false }}>
          <If when={p.query}><ClearSearch clear={() => { change(""); field?.focus(); }} /></If>
          <If when={browse() && !emptyFiles() && scopeOptions().length > 1}>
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
          </If>
          <If when={browse() && !emptyFiles()}>
            <If when={scopeOptions().length === 1}>
              <Text class="max-w-[144px] line-clamp-1 text-[12px] text-secondary-foreground">{scopeOptions()[0].label}</Text>
            </If>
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
        listStyle={isCalcHero() || !rows().length
          ? { display: "none" }
          : { marginTop: listOffset(), marginRight: browse() ? PREVIEW_WIDTH : 0 }}
        loading={!profile() || (!matches().length && loading())}
        items={rows().map(r => ({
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
              <If when={!history()}>
                <View class="size-5 items-center justify-center">
                  <RowIcon id={entry.id} kind={entry.keywords[0] ?? ""} group={entry.group ?? ""} icon={item?.icon} />
                </View>
              </If>
              <If
                when={entry.group === "Files"}
                else={<Text style={{ numberOfLines: 1 }} class="flex-1 text-[14px] text-foreground">{entry.label}</Text>}
              >
                <View class="flex-1">
                  <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="text-[14px] text-foreground">
                    {entry.label}
                  </Text>
                  <Text style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }} class="text-[11px] text-muted-foreground">
                    {entry.keywords[1]}
                  </Text>
                </View>
              </If>
              <If when={entry.checked && entry.group !== "Favorites"}><Icon name="star" size={13} tone="muted" /></If>
              <If when={!history() && !web() && entry.group !== "Suggestions" && entry.group !== "Favorites" && entry.group !== "Files"
                && !(entry.group === "Results" && onlyCommands())}>
                <Text class="max-w-[180px] line-clamp-1 text-[12px] text-muted-foreground">{entry.keywords[0]}</Text>
              </If>
            </View>
          );
        }}
        empty={
          <View class="flex-1 items-center justify-center gap-2.5" style={{ marginTop: listOffset() }} desktop={{ windowDrag: false }}>
            <Text class="text-[14px] text-muted-foreground">{!browse() ? "No results" : emptyFiles() ? "Choose which folders to search" :
              response.error() ? "Couldn’t search these folders" : "No matching files or folders"}</Text>
            <If when={browse()}>
              <Control id="choose-folders" label="File Search Settings" press={() => p.settings("files")} />
            </If>
          </View>
        }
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
          <Scroll class="absolute inset-x-0 bottom-12" style={{ top: SEARCH_HEIGHT }} contentClass="px-3 pt-3 gap-3">
            <Button
              testID="calc-card"
              accessibilityLabel={answer().id === "translate" ? `Copy ${answer().kind} translation: ${answer().label}` : `${p.query.trim()} equals ${answer().label}`}
              onPress={() => run(answer())}
              class={`${cardSurface} px-5 py-4 flex-row items-center gap-3 hover:bg-accent focus-visible:bg-accent`}
            >
              <View class="flex-1 min-w-0 gap-1">
                <If when={answer().id === "translate"}>
                  <Text class="text-[12px] text-secondary-foreground">{answer().kind}</Text>
                </If>
                <Text testID="calc-answer" class={answer().id === "translate" ? "text-[18px] text-foreground" : "text-[24px] font-semibold tabular-nums text-foreground"}>
                  {answer().label}
                </Text>
              </View>
              <Icon name="copy" size={16} tone="secondary" />
            </Button>
            <If when={answer().id === "calc" && recentList().length > 0}>
              <View testID="calc-recent" role="region" accessibilityLabel="Recent calculations" class={panel() ? "gap-1 mr-[264px]" : "gap-1"}>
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
                        <Text class="max-w-[55%] text-[13px] tabular-nums text-secondary-foreground line-clamp-1">{item().target}</Text>
                      </Button>
                    );
                  }}
                </Each>
              </View>
            </If>
          </Scroll>
        )}
      </If>
      <If when={browse() ? selected() : undefined}>
        {row => (
          <FilePreview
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
            settings={() => p.settings("widgets")} error={p.fail} onReady={items => controls = items} />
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
      <ActionPanel picker="applications" items={menu().apps} close={() => handlers.set(undefined)} run={id => {
        const row = menu().row;
        close();
        p.run(row, "open-with", [id]);
      }} />}
    </If>
  </>;
}
