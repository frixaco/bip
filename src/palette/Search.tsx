import { Image, Text, View, computed, effect, keymap, resource, signal, untracked } from "nsh";
import { Bip, type ResultRow } from "bip-native";
import { providerResults } from "../features/extensions";
import { cardActions, type CardAction } from "../state/cards";
import { actions } from "../state/commands";
import { fileRevision, message, profile, save, widgets } from "../state/profile";
import { ActionPanel, ClearSearch, Footer, Hint, Results, type CommandRef } from "../ui";
import { Control } from "../ui/Controls";
import { unfocusedRow } from "../ui/tokens";
import { Widgets } from "./Widgets";

type Details = { icon?: string; kind: string; size?: number; created?: string; modified?: string };

function fileSize(bytes?: number) {
  if (bytes == null) return;
  if (bytes < 1000) return `${bytes} ${bytes === 1 ? "byte" : "bytes"}`;
  const units = ["KB", "MB", "GB", "TB", "PB", "EB"];
  let size = bytes / 1000, unit = 0;
  while (size >= 999.95 && unit < units.length - 1) { size /= 1000; unit++; }
  return `${Number(size.toFixed(1))} ${units[unit]}`;
}

function Preview(p: { row: ResultRow; query: string; hidden: boolean }) {
  const info = resource(() => ({ id: p.row.id, query: p.query, hidden: p.hidden }),
    async key => await Bip.preview(key.id, key.query, key.hidden) as Details);
  const data = () => info.state() === "ready" ? info() : undefined;
  const details = computed(() => {
    const file = data();
    if (!file) return [];
    const kind = !file.kind || file.kind === p.row.kind ? p.row.kind : `${file.kind.toUpperCase()} file`;
    const exactSize = (file.size ?? 0) >= 1000 ? `${file.size} bytes` : undefined;
    return [["Kind", kind], ["Size", fileSize(file.size), exactSize],
      ["Created", file.created], ["Modified", file.modified]];
  });
  return <View class="absolute top-[60px] right-0 bottom-0 w-[292px] px-5 py-4 border-l border-border gap-2">
    <View class="h-14 items-center justify-center">
      <If when={data()?.icon}>{src => <Image src={src()} class="size-14" />}</If>
      <If when={info.loading()}><Text class="text-xs text-muted-foreground">Loading preview…</Text></If>
    </View>
    <Text tooltip={<Hint align="end" text={p.row.label} />} style={{ numberOfLines: 1, textOverflow: "ellipsis-middle" }}
      class="text-[15px] text-foreground font-semibold">{p.row.label}</Text>
    <Text tooltip={<Hint align="end" text={p.row.target} />} style={{ userSelect: "text", numberOfLines: 1, textOverflow: "ellipsis-middle" }}
      class="text-[12px] text-muted-foreground">{p.row.target.slice(0, p.row.target.lastIndexOf("/")) || "/"}</Text>
    <If when={info.error()}>
      <Text class="text-[12px] text-destructive line-clamp-2" tooltip={<Hint align="end" text={String(info.error())} />}>Preview unavailable</Text>
      <Control id="retry-preview" label="Try Again" press={() => info.refetch()} />
    </If>
    <Each of={details()}>{pair => <If when={pair()[1]}>
      <View class="flex-row items-center justify-between gap-2">
        <Text class="text-[12px] text-muted-foreground">{pair()[0]}</Text>
        <Text class="max-w-[176px] text-[12px] text-foreground line-clamp-1" style={{ userSelect: "text" }}
          tooltip={<Hint align="end" text={pair()[2] ?? pair()[1]!} />}>
          {pair()[1]}
        </Text>
      </View>
    </If>}</Each>
  </View>;
}

export function Search(p: {
  page: string; query: string; revision: number; hidden: boolean; visible: boolean; error: string;
  toggleHidden: () => void;
  set: (s: string) => void; fail: (s: string) => void; back: () => void; hide: () => void;
  settings: (section: string) => void; run: (item?: ResultRow, action?: string, args?: string[]) => void;
}) {
  let field: CommandRef | undefined;
  const highlight = signal<string | null>(null);
  const panel = signal(false);
  const handlers = signal<{ row: ResultRow; apps: { id: string; label: string }[] }>();
  let opening: object | undefined;
  const card = signal(-1);
  const browse = () => p.page === "files.search";
  const history = () => p.page === "calc.history";
  const web = () => p.page === "web.search";
  const home = () => !p.page && !p.query;
  const hiddenCards = () => !!profile()?.values.launcher?.widgets_hidden;
  const cards = computed(() => home() && !hiddenCards() ? widgets() : []);
  const active = computed(() => p.visible && !panel() && cards().length > 0);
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
    const hits = result && result.key === request() ? result.hits : [];
    return matches().concat(hits, suggestions());
  });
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
    return list;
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
      return items.find(a => a.id === (action ?? "open"))?.run();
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
  effect(() => {
    p.page; p.revision;
    card.set(-1);
    highlight.set(null);
    untracked(() => {
      const first = rows()[0];
      if (first) field?.highlight(first.id);
      close();
    });
  });
  keymap.bind("mod+k", toggle, { when: "always" });
  effect(() => {
    if (handlers()) return;
    // A dotfile may be the only match, or sit below a selected app.
    if (request() && !history() && !panel() && !selected()?.actions.includes("hidden")) {
      keymap.bind("shift+mod+.", p.toggleHidden, { when: "always" });
    }
    if (active() && card() < 0 && selected() === rows()[0]) {
      keymap.bind("up", () => card.set(0), { when: "always", overFocused: true });
    }
    for (const choice of choices().slice(1)) {
      if (choice.shortcut) keymap.bind(choice.shortcut, () => run(selected(), choice.id), { when: "always" });
      if (choice.shortcut === "mod+." && selected()?.kind === "Quicklink") {
        keymap.bind("mod+f", () => run(selected(), choice.id), { when: "always" });
      }
    }
  });
  const loading = () => !!request() && response.loading();
  const emptyFiles = () => browse() && !profile()?.files;
  const placeholder = () => browse() ? "Search files and folders…" : history() ? "Search calculations…" : web() ? "Search the web…" : "Search or calculate…";
  const cardHeight = () => cards().length * 72;
  // Submitting the search field and choosing a row both emit Command.onSelect.
  // Only a pointer over the list should take focus back from the cards.
  function pointAt(y: number) {
    if (y >= 60 + cardHeight()) card.set(-1);
  }
  return <>
    <View class="flex-1" onTouchStartCapture={e => pointAt(e.pageY)}>
      <Results ref={ref => field = ref} query={p.query} placeholder={placeholder()} loadIcon={Bip.icon}
        onMouseMove={widget() ? e => pointAt(e.pagePosition.y) : undefined}
        itemClass={widget() ? unfocusedRow : undefined}
        searchPrefix={p.page ? <Control id="back" label="‹ Back" press={p.back} /> : undefined}
        searchSuffix={<If when={!panel()}><View class="flex-row items-center gap-2">
          <If when={p.query}><ClearSearch clear={() => { change(""); field?.focus(); }} /></If>
          <If when={browse() && !emptyFiles()}>
            <Control id="toggle-hidden" label={p.hidden ? "Hide hidden files" : "Show hidden files"}
              press={() => { p.toggleHidden(); field?.focus(); }} />
          </If>
        </View></If>}
        listStyle={{ marginTop: cardHeight(), marginRight: browse() && rows().length ? 292 : 0 }}
        loading={!profile() || (!matches().length && loading())}
        items={rows().map(r => ({ id: r.id, label: r.label, group: r.group,
          keywords: r.group === "Files" ? [r.kind, r.target.split("/").at(-2) || "/", r.target] :
            r.actions.includes("quit-app") ? [r.kind, "Running"] : [r.kind],
          checked: r.actions.includes("unfavorite"), disabled: !r.actions.length }))}
        empty={browse() ? <View class="absolute inset-x-0 top-[135px] items-center gap-3">
          <Text class="text-[15px] text-muted-foreground">{emptyFiles() ? "Choose which folders to search" :
            response.error() ? "Couldn’t search these folders" : "No matching files or folders"}</Text>
          <Control id="choose-folders" label="File Search Settings" press={() => p.settings("files")} />
        </View> : undefined}
        onQueryChange={e => change(e.query)}
        onHighlightChange={e => highlight.set(e.highlighted)} onCancel={p.back}
        onSelect={e => run(rows().find(r => r.id === e.id))} />
      <If when={browse() ? selected() : undefined}>{row => <Preview row={row()} query={p.query} hidden={p.hidden} />}</If>
      <View class="absolute inset-x-0 top-[60px]">
        <Widgets rows={cards()} selected={card()} select={card.set} visible={p.visible} active={active()} connect={!!profile()?.values.launcher?.usage}
          hide={p.hide} settings={() => p.settings("widgets")} error={p.fail} onReady={items => controls = items} />
      </View>
    </View>
    <Footer primary={panel() ? undefined : choices()[0]?.label} onRun={() => run(selected())} onActions={toggle}
      message={panel() ? widget() ? "Widget actions" : `${handlers() ? "Open With" : "Actions"} · ${selected()?.label}` :
        String(p.error || message() || (request() && response.error()) || rateError() ||
        (profile()?.shortcutError ? `${profile()?.shortcutError}` : !profile() ? "Loading apps…" : loading() ? "Searching…" :
          p.hidden && request() && !history() ? "Hidden files included" : browse() && rows().length ?
          `⌘↵ ${choices()[1]?.label}` : ""))} />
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
