import { Scroll, Text, View, computed, effect, keymap, resource, signal } from "nsh";
import { Button, Input } from "nsh/base";
import { Bip, Extensions, type ResultRow } from "bip-native";
import { ExtensionView, ManageExtensions } from "../features/extensions";
import { power, runPower } from "../state/power";
import { profile, quit, refresh } from "../state/profile";
import {
  ActionPanel,
  BackButton,
  Chip,
  ClearSearch,
  Control,
  DialogBox,
  HelpButton,
  Icon,
  IconButton,
  LENSES,
  LensStrip,
  Surface,
  Toast,
  type LensId,
  type ShortcutHint,
} from "../ui";
import { searchBar, searchText } from "../ui/tokens";
import { History } from "../features/clipboard";
import { Emoji } from "../features/emoji";
import { Mixer } from "../features/mixer";
import { Search } from "./Search";
import { Prompt, hud, type Outcome } from "./Prompt";

type Props = {
  hide: (clean?: boolean) => void;
  show: () => void;
  visible: boolean;
  focused?: boolean;
  settings: (section?: string, row?: ResultRow) => void;
  connect: (
    run: (row: ResultRow, args: string[], background?: boolean) => void,
    search: (text: string) => void,
    page: () => string,
    reset: () => void,
    onHide: () => void,
  ) => void;
  clean: () => void;
};

type ServerRow = { id: string; name: string; pid: number; port: number | null; url: string | null };

const SERVERS_SHORTCUTS: readonly ShortcutHint[] = [
  { label: "Open in browser", keys: "↵" },
  { label: "Copy address", keys: "⌘↵" },
  { label: "Actions menu", keys: "⌘K" },
  { label: "Switch lens", keys: "Tab" },
  { label: "Clear / Back", keys: "Esc" },
];

const SETTINGS_VIEWS: Record<string, string> = {
  "bip.settings": "general",
  "files.settings": "files",
  "clipboard.settings": "clipboard",
  "keep-awake.settings": "keep_awake",
  widgets: "widgets",
  links: "links",
  hotkeys: "hotkeys",
  island: "island",
  switcher: "switcher",
};

const LENS_TO_PAGE: Record<LensId, string> = {
  all: "",
  clipboard: "clipboard.history",
  mixer: "mixer",
  files: "files.search",
  servers: "servers",
};

const PAGE_TO_LENS: Record<string, LensId> = {
  "": "all",
  "clipboard.history": "clipboard",
  mixer: "mixer",
  "files.search": "files",
  servers: "servers",
};

const COPY_ACTIONS = new Set(["copy", "paste", "unformatted", "equation", "path", "name", "bundle", "deeplink"]);
const REFRESH_ACTIONS = new Set([
  "favorite", "unfavorite", "move-up", "move-down", "forget", "exclude", "duplicate", "trash", "delete-link",
]);
const POWER_ACTIONS = new Set(["start", "stop", "extend", "toggle"]);

function textForCopyAction(row: ResultRow, action: string, input: string) {
  switch (action) {
    case "name": return row.label;
    case "bundle": return row.id;
    case "unformatted": return Bip.calculationText(input, row.target, action);
    case "equation": return `${input} = ${row.target}`;
    case "deeplink": return `bip://run/${encodeURIComponent(row.id)}`;
    default: return row.target;
  }
}

function ServersView(p: { selectLens: (lens: LensId) => void; back: () => void; hide: () => void }) {
  const filter = signal("");
  const selectedId = signal<string | null>(null);
  const panel = signal(false);
  const helpOpen = signal(false);
  const confirmForce = signal<ServerRow | null>(null);
  const error = signal("");
  const servers = resource(() => Bip.request({ method: "servers.list" }) as Promise<ServerRow[]>);
  const rows = computed(() => {
    const q = filter().trim().toLowerCase();
    const list = servers() ?? [];
    if (!q) return list;
    return list.filter(item =>
      item.name.toLowerCase().includes(q) ||
      (item.url?.toLowerCase().includes(q) ?? false) ||
      String(item.port ?? item.pid).includes(q));
  });
  const selected = computed(() => rows().find(item => item.id === selectedId()) ?? rows()[0]);

  function refreshServers() {
    error.set("");
    servers.refetch();
  }

  function moveSelection(step: 1 | -1) {
    const list = rows();
    if (!list.length) return;
    const current = selected();
    const index = current ? list.findIndex(item => item.id === current.id) : 0;
    const next = list[(index + step + list.length) % list.length];
    if (next) selectedId.set(next.id);
  }

  async function executeStop(row: ServerRow, force: boolean) {
    error.set("");
    try {
      await Bip.request({ method: "servers.stop", id: row.id, force });
      servers.refetch();
    } catch (e) {
      error.set(String(e));
    }
  }

  async function runServerAction(action: string, row = selected()) {
    if (!row) return;
    panel.set(false);
    helpOpen.set(false);
    if (action === "force-quit") {
      confirmForce.set(row);
      return;
    }
    error.set("");
    try {
      if (action === "open") {
        await Bip.request({ method: "servers.open", id: row.id });
        p.hide();
      } else if (action === "copy" && row.url) {
        await Bip.write(row.url, false);
        p.hide();
      } else if (action === "stop") {
        await executeStop(row, false);
      }
    } catch (e) {
      error.set(String(e));
    }
  }

  const menuItems = computed(() => {
    const row = selected();
    if (!row) return [];
    const items = [];
    if (row.url) {
      items.push({ id: "open", label: "Open in Browser" });
      items.push({ id: "copy", label: "Copy Address" });
    }
    items.push({ id: "stop", label: "Stop Server" });
    items.push({ id: "force-quit", label: "Force Stop Server" });
    return items;
  });

  function cycleLens(step: 1 | -1) {
    const idx = LENSES.findIndex(item => item.id === "servers");
    const next = LENSES[(idx + step + LENSES.length) % LENSES.length];
    p.selectLens(next.id);
  }

  effect(() => {
    if (confirmForce()) return;
    keymap.bind("mod+k", () => {
      helpOpen.set(false);
      if (panel()) panel.set(false);
      else if (menuItems().length) panel.set(true);
    }, { when: "always" });
    if (panel()) return;
    keymap.bind("escape", () => {
      if (helpOpen()) helpOpen.set(false);
      else if (filter()) filter.set("");
      else p.back();
    }, { when: "always" });
    keymap.bind("tab", () => cycleLens(1), { when: "always", overFocused: true });
    keymap.bind("shift+tab", () => cycleLens(-1), { when: "always", overFocused: true });
    keymap.bind("down", () => moveSelection(1), { when: "always", overFocused: true, repeat: true });
    keymap.bind("up", () => moveSelection(-1), { when: "always", overFocused: true, repeat: true });
    keymap.bind("enter", () => {
      const row = selected();
      if (row?.url) void runServerAction("open", row);
    }, { when: "always", overFocused: true });
    keymap.bind("mod+enter", () => {
      const row = selected();
      if (row?.url) void runServerAction("copy", row);
    }, { when: "always", overFocused: true });
  });

  const displayAddress = (row: ServerRow) => row.url ? row.url.replace(/^https?:\/\//, "") : row.name;

  return <View testID="servers-view" class="flex-1">
    <View class={searchBar} desktop={{ windowDrag: true }}>
      <Icon name="server" size={16} tone="primary" />
      <Input
        testID="servers-search"
        accessibilityLabel="Filter dev servers"
        placeholder="Filter dev servers…"
        autoFocus
        value={filter()}
        onChange={e => filter.set(e.value)}
        onSubmit={() => {
          const row = selected();
          if (row?.url) void runServerAction("open", row);
        }}
        desktop={{ windowDrag: false }}
        class={searchText}
      />
      <If when={filter()}>
        <View desktop={{ windowDrag: false }}>
          <ClearSearch clear={() => filter.set("")} />
        </View>
      </If>
      <View desktop={{ windowDrag: false }}>
        <IconButton id="servers-refresh" icon="refresh" label="Refresh servers" press={refreshServers} />
      </View>
    </View>
    <View desktop={{ windowDrag: true }}>
      <LensStrip active="servers" select={p.selectLens} />
    </View>
    <Scroll testID="servers-list" accessibilityLabel="Running dev servers" class="flex-1" contentClass="px-2 py-2 pb-12 gap-1">
      <If when={!rows().length}>
        <View class="pt-16 items-center gap-2.5">
          <Icon name="server" size={20} tone="muted" />
          <Text class="text-[14px] text-muted-foreground">
            {servers.loading()
              ? "Checking dev servers…"
              : servers.error()
                ? "Couldn’t check dev servers"
                : filter()
                  ? "No matching dev servers"
                  : "No dev servers running"}
          </Text>
          <If when={!!servers.error() && !servers.loading()}>
            <Control id="servers-retry" label="Try Again" press={refreshServers} />
          </If>
        </View>
      </If>
      <Each of={rows()} key={item => item.id}>
        {item => {
          const active = () => selected()?.id === item().id;
          return <View
            testID={`palette-server-${item().id}`}
            accessibilityState={{ selected: active() }}
            class={`h-10 flex-row items-center gap-2.5 px-2.5 rounded-[9px] ${active() ? "bg-accent" : "hover:bg-secondary"}`}
          >
            <Button
              testID={`palette-server-open-${item().id}`}
              accessibilityLabel={`${item().name}, ${item().url ?? `PID ${item().pid}`}`}
              onPress={() => {
                selectedId.set(item().id);
                if (item().url) void runServerAction("open", item());
              }}
              class="flex-1 flex-row items-center gap-2.5 h-full"
            >
              <Icon name="server" size={15} tone={active() ? "primary" : "secondary"} />
              <Text class="text-[14px] text-foreground line-clamp-1">{displayAddress(item())}</Text>
              <Text class="flex-1 text-[12px] text-muted-foreground line-clamp-1">
                {item().url ? item().name : `PID ${item().pid}`}
              </Text>
            </Button>
            <If when={item().url}>
              <Chip
                id={`palette-server-copy-${item().id}`}
                icon="copy"
                label="Copy"
                press={() => void runServerAction("copy", item())}
              />
            </If>
            <Chip
              id={`palette-server-stop-${item().id}`}
              icon="stop"
              label="Stop"
              tone="destructive"
              press={() => void runServerAction("stop", item())}
            />
          </View>;
        }}
      </Each>
    </Scroll>
    <If when={String(error() || servers.error() || "")}>
      {text => (
        <View class="absolute left-3 right-12 bottom-3">
          <Toast id="servers-toast" message={text()} icon="alert" tone="destructive" />
        </View>
      )}
    </If>
    <If when={!panel() && !confirmForce()}>
      <View class="absolute right-3 bottom-3">
        <HelpButton shortcuts={SERVERS_SHORTCUTS} open={helpOpen()} onOpenChange={helpOpen.set} />
      </View>
    </If>
    <If when={panel()}>
      <ActionPanel items={menuItems()} close={() => panel.set(false)} run={id => void runServerAction(id)} />
    </If>
    <If when={confirmForce()}>
      {target => (
        <DialogBox
          id="servers-force-dialog"
          open
          destructive
          title={`Force stop ${target().name}?`}
          description="This terminates the process immediately without letting it clean up."
          onClose={() => confirmForce.set(null)}
          actions={
            <>
              <Control id="servers-force-cancel" label="Cancel" press={() => confirmForce.set(null)} />
              <Control
                id="servers-force-confirm"
                label="Force Stop"
                selected
                press={() => {
                  const row = target();
                  confirmForce.set(null);
                  void executeStop(row, true);
                }}
              />
            </>
          }
        />
      )}
    </If>
  </View>;
}

export function Palette(p: Props) {
  const page = signal("");
  const query = signal("");
  const hiddenOverride = signal<boolean>();
  const hidden = computed(() => hiddenOverride() ?? profile()?.values.files?.hidden ?? false);
  const toggleHidden = () => hiddenOverride.set(!hidden());
  const error = signal("");
  const revision = signal(0);
  const prompt = signal<{row: ResultRow; action: string; result: Outcome; args: string[]}>();
  const searching = computed(() => ["", "files.search", "web.search", "calc.history"].includes(page()));
  let previous = "";
  let running: object | undefined;

  function dismiss() {
    const result = prompt()?.result;
    if (result?.kind === "confirm") Bip.cancelConfirmation(result.token);
    prompt.set(undefined);
  }

  function navigate(id: string, value = "") {
    running = undefined;
    if (!page() && id) previous = query();
    else if (!id && !value) previous = "";
    page.set(id);
    query.set(value);
    dismiss();
    error.set("");
    revision.update(n => n + 1);
  }

  function selectLens(lens: LensId) {
    const next = LENS_TO_PAGE[lens];
    if (page() === next) return;
    navigate(next, "");
  }

  function cycleLensFrom(current: LensId, step: 1 | -1) {
    const idx = LENSES.findIndex(item => item.id === current);
    const next = LENSES[(idx + step + LENSES.length) % LENSES.length];
    selectLens(next.id);
  }

  function back() {
    running = undefined;
    if (prompt()) {
      dismiss();
      error.set("");
    } else if (page()) navigate("", previous);
    else p.hide();
  }

  function onHide() {
    if (prompt()?.result.kind === "confirm") back();
  }

  function resetView() {
    previous = "";
    hiddenOverride.set(undefined);
    navigate("");
  }

  const hide = () => p.hide(true);
  function view(id: string) {
    if (id in SETTINGS_VIEWS) return p.settings(SETTINGS_VIEWS[id]);
    if (id === "cleaning.start") return p.clean();
    p.show();
    navigate(id);
  }

  async function run(row: ResultRow | undefined, action = row?.actions[0], args: string[] = [], token?: string, background = false) {
    if (!row || !action || running) return;
    const request = running = {};
    error.set("");
    const input = page() === "web.search" ? `web ${query()}` : query();
    try {
      if (action === "quit") return quit();
      if (action === "view") return view(row.id);
      if (action === "insert") { p.show(); return navigate("", row.target); }
      if (POWER_ACTIONS.has(action)) {
        await runPower(action, row.target || undefined);
        if (running !== request) return;
        if (!background) hide();
        return hud.set(`Keep Awake · ${power().label}`);
      }
      if (action === "extension") {
        const text = await Extensions.invoke(`action:${row.id.slice(4)}`, "");
        if (running !== request) return;
        if (!background) hide();
        if (typeof text === "string") hud.set(text);
        return;
      }
      if (action === "assign") return p.settings("hotkeys", row);
      if (action === "fill") { p.show(); return navigate("", `${row.id.slice(5)} `); }
      if (action === "save-link" || action === "edit-link") return p.settings("links", row);
      if (action === "duplicate-link") return p.settings("links", { ...row, id: `duplicate:${row.id.slice(5)}` });
      if (action === "hidden") return toggleHidden();
      if (action === "history") { p.show(); return navigate("calc.history"); }
      if (action === "rates") {
        await Bip.rates(true);
        return revision.update(n => n + 1);
      }
      if (row.id === "calc") await Bip.remember(input, row.target);
      if (action === "use") { p.show(); return navigate("", row.target); }
      if (action === "swap") { p.show(); return navigate("", Bip.calculationText(input, row.target, action)); }
      if (COPY_ACTIONS.has(action)) {
        const warning = await Bip.write(textForCopyAction(row, action, input), action === "paste");
        if (warning) {
          if (background) p.show();
          return error.set(warning);
        }
      } else {
        const result = (action === "run" ? await Bip.runCommand(row.id, input, args, output => {
          if (running === request) {
            if (background) p.show();
            prompt.set({ row, action, args, result: { kind: "running", output } });
          }
        }, token) : await Bip.perform(row.id, input, action, page() === "files.search", hidden(), args, token)) as Outcome | null;
        if (running !== request) return;
        if (result?.kind === "done" && result.mode === "hud") {
          prompt.set(undefined);
          if (!background) hide();
          return hud.set(result.output || "Finished");
        }
        if (result && (result.kind !== "done" || result.mode !== "silent")) {
          if (background) p.show();
          return prompt.set({ row, action, result, args });
        }
        prompt.set(undefined);
        if (REFRESH_ACTIONS.has(action)) {
          await refresh("state");
          return revision.update(n => n + 1);
        }
      }
      if (!background || p.visible) hide();
    } catch (e) {
      if (running !== request) return;
      if (background) p.show();
      const task = prompt();
      if (action === "run" && row.kind === "Script") {
        const output = task?.result.kind === "running" ? task.result.output : "";
        prompt.set({ row, action, args, result: { kind: "done", mode: "output", output } });
      }
      error.set(String(e));
    } finally {
      if (running === request) running = undefined;
    }
  }
  p.connect(
    (row, args, background = false) => {
      if (!background) navigate("");
      void run(row, undefined, args, undefined, background);
    },
    text => navigate("", text),
    () => page(),
    resetView,
    onHide,
  );
  keymap.bind("mod+,", () => p.settings(), { when: "always" });
  const extensions = computed(() => page() === "extensions" || page().startsWith("ext:"));
  effect(() => { if (extensions()) keymap.bind("escape", back, { when: "always" }); });
  effect(() => {
    if (prompt()) return;
    const current = PAGE_TO_LENS[page()];
    if (current !== "clipboard" && current !== "mixer") return;
    keymap.bind("tab", () => cycleLensFrom(current, 1), { when: "always", overFocused: true });
    keymap.bind("shift+tab", () => cycleLensFrom(current, -1), { when: "always", overFocused: true });
  });
  return <Surface focused={p.focused}>
    <If when={!prompt()}>
      <Each of={searching() ? [page()] : []}>{id =>
        <Search page={id()} query={query()} set={query.set} revision={revision()} hidden={hidden()}
          toggleHidden={toggleHidden} selectLens={selectLens} visible={p.visible} back={back} hide={hide}
          settings={p.settings} run={run} error={error()} fail={error.set} />
      }</Each>
      <If when={page() === "clipboard.history"}>
        <View class="flex-1">
          <View desktop={{ windowDrag: true }}>
            <LensStrip active="clipboard" select={selectLens} />
          </View>
          <History back={back} hide={hide} settings={() => p.settings("clipboard")} />
        </View>
      </If>
      <If when={page() === "emoji"}><Emoji back={back} hide={hide} settings={() => p.settings()} /></If>
      <If when={page() === "mixer"}>
        <View class="flex-1">
          <View desktop={{ windowDrag: true }}>
            <LensStrip active="mixer" select={selectLens} />
          </View>
          <Mixer back={back} />
        </View>
      </If>
      <If when={page() === "servers"}>
        <ServersView selectLens={selectLens} back={back} hide={hide} />
      </If>
      <If when={extensions()}>
        <View class={searchBar} desktop={{ windowDrag: true }}>
          <View desktop={{ windowDrag: false }}>
            <BackButton id="back" back={back} />
          </View>
          <Text class="text-[15px] font-medium text-foreground">{Bip.find(page())?.label}</Text>
        </View>
        <If when={page() === "extensions"} else={<ExtensionView command={page()} />}>
          <ManageExtensions onOpen={id => run(Bip.find(id) ?? undefined)} onChange={() => refresh("extensions")} />
        </If>
      </If>
    </If>
    <If when={prompt()}>{task =>
      <Prompt title={task().row.label} result={task().result} error={error()} back={back}
        submit={(args, token) => run(task().row, task().action, args ?? task().args, token)} />}
    </If>
  </Surface>;
}
