import { Text, View, computed, effect, keymap, signal } from "nsh";
import { Bip, Extensions, type ResultRow } from "bip-native";
import { History } from "../features/clipboard";
import { Emoji } from "../features/emoji";
import { ExtensionView, ManageExtensions } from "../features/extensions";
import { Mixer } from "../features/mixer";
import { ServersView } from "../features/servers";
import { power, runPower } from "../state/power";
import { profile, quit, refresh } from "../state/profile";
import { BackButton, IconButton, LENSES, Surface, type LensId } from "../ui";
import { focusPaletteInput } from "../ui/paletteFocus";
import { searchBar } from "../ui/tokens";
import { Prompt, hud, type Outcome } from "./Prompt";
import { Search } from "./Search";

type Props = {
  hide: () => void;
  hideForAction: () => void;
  show: () => void;
  visible: boolean;
  focused?: boolean;
  settings: (section?: string, row?: ResultRow) => void;
  connect: (
    run: (row: ResultRow, args: string[], background?: boolean) => void,
    search: (text: string) => void,
    reset: () => void,
    onHide: () => void,
    activeScripts: () => number,
  ) => void;
  clean: () => void;
};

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
const EXIT_ACTIONS = new Set([
  ...COPY_ACTIONS, ...POWER_ACTIONS, "extension", "run", "open", "open-with", "reveal", "link",
  "contents", "info", "terminal", "edit", "copy-file", "paste-file", "restart-app",
]);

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

export function Palette(p: Props) {
  const page = signal("");
  const query = signal("");
  const hiddenOverride = signal<boolean>();
  const hidden = computed(() => hiddenOverride() ?? profile()?.values.files?.hidden ?? false);
  const toggleHidden = () => hiddenOverride.set(!hidden());
  const error = signal("");
  const revision = signal(0);
  const prompt = signal<{ row: ResultRow; action: string; result: Outcome; args: string[] }>();
  const runningScripts = signal(0);
  const activeScriptCount = () => Math.max(runningScripts(), prompt()?.result.kind === "running" ? 1 : 0);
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
    if (page() === next) return focusPaletteInput();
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

  function view(id: string) {
    if (id in SETTINGS_VIEWS) return p.settings(SETTINGS_VIEWS[id]);
    if (id === "cleaning.start") return p.clean();
    p.show();
    if (page() !== id || prompt()) navigate(id);
  }

  async function run(row: ResultRow | undefined, action = row?.actions[0], args: string[] = [], token?: string, background = false) {
    if (!row || !action || (running && !background)) return;
    const request = running = {};
    error.set("");
    const submitted = query();
    const input = page() === "web.search" ? `web ${submitted}` : submitted;
    const exiting = !background && EXIT_ACTIONS.has(action);
    if (exiting) p.hideForAction();
    function resume() {
      // Once output is streaming, dismissing it must stick across later chunks.
      if ((background || exiting) && prompt()?.result.kind !== "running") p.show();
    }
    function clearSubmitted() {
      if (exiting && query() === submitted) query.set("");
    }
    const isScriptRun = action === "run";
    if (isScriptRun) runningScripts.update(n => n + 1);
    try {
      if (action === "quit") return quit();
      if (action === "view") return view(row.id);
      if (action === "insert") { p.show(); return navigate("", row.target); }
      if (POWER_ACTIONS.has(action)) {
        await runPower(action, row.target || undefined);
        if (running !== request) return;
        clearSubmitted();
        return hud.set(`Keep Awake · ${power().label}`);
      }
      if (action === "extension") {
        const text = await Extensions.invoke(`action:${row.id.slice(4)}`, "");
        if (running !== request) return;
        clearSubmitted();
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
        if (running !== request) return;
        if (warning) {
          resume();
          return error.set(warning);
        }
        return clearSubmitted();
      } else {
        const result = (action === "run" ? await Bip.runCommand(row.id, input, args, output => {
          if (running === request) {
            resume();
            prompt.set({ row, action, args, result: { kind: "running", output } });
          }
        }, token) : await Bip.perform(row.id, input, action, page() === "files.search", hidden(), args, token)) as Outcome | null;
        if (running !== request) return;
        if (!result || result.kind === "done") clearSubmitted();
        if (result?.kind === "done" && result.mode === "hud") {
          prompt.set(undefined);
          return hud.set(result.output || "Finished");
        }
        if (result && (result.kind !== "done" || result.mode !== "silent")) {
          resume();
          return prompt.set({ row, action, result, args });
        }
        prompt.set(undefined);
        if (REFRESH_ACTIONS.has(action)) {
          await refresh("state");
          return revision.update(n => n + 1);
        }
      }
    } catch (e) {
      if (running !== request) return;
      resume();
      const task = prompt();
      if (action === "run" && row.kind === "Script") {
        const output = task?.result.kind === "running" ? task.result.output : "";
        prompt.set({ row, action, args, result: { kind: "done", mode: "output", output } });
      }
      error.set(String(e));
    } finally {
      if (isScriptRun) runningScripts.update(n => Math.max(0, n - 1));
      if (running === request) running = undefined;
    }
  }
  p.connect(
    (row, args, background = false) => {
      if (!background) navigate("");
      void run(row, undefined, args, undefined, background);
    },
    text => navigate("", text),
    resetView,
    onHide,
    activeScriptCount,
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
          toggleHidden={toggleHidden} selectLens={selectLens} visible={p.visible} back={back}
          settings={p.settings} run={run} error={error()} fail={error.set} />
      }</Each>
      <If when={page() === "clipboard.history"}>
        <History back={back} hide={p.hideForAction} show={p.show} settings={() => p.settings("clipboard")} selectLens={selectLens} />
      </If>
      <If when={page() === "emoji"}>
        <Emoji back={back} hide={p.hideForAction} show={p.show} settings={() => p.settings()} />
      </If>
      <If when={page() === "mixer"}>
        <Mixer back={back} selectLens={selectLens} />
      </If>
      <If when={page() === "servers"}>
        <ServersView selectLens={selectLens} back={back} hide={p.hideForAction} show={p.show} />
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
    <View class="absolute right-3 top-3" desktop={{ windowDrag: false }}>
      <IconButton id="palette-close" label="Close palette" icon="x" press={p.hide} />
    </View>
  </Surface>;
}
