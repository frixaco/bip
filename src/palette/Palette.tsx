import { Text, View, computed, effect, keymap, signal, untracked } from "nsh";
import { Bip, Extensions, type ResultRow } from "bip-native";
import { ExtensionView, ManageExtensions } from "../features/extensions";
import { power, runPower } from "../state/power";
import { profile, quit, refresh } from "../state/profile";
import { Surface } from "../ui";
import { Control } from "../ui/Controls";
import { History } from "../ui/History";
import { Emoji } from "../ui/Emoji";
import { Mixer } from "../ui/Mixer";
import { Search } from "./Search";
import { Prompt, hud, type Outcome } from "./Prompt";

type Props = {
  hide: (clean?: boolean) => void;
  reset: number;
  visible: boolean;
  settings: (section?: string, row?: ResultRow) => void;
  connect: (run: (row: ResultRow, args: string[]) => void, search: (text: string) => void) => void;
  clean: () => void;
};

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
    page.set(id);
    query.set(value);
    dismiss();
    error.set("");
    revision.update(n => n + 1);
  }
  function back() {
    running = undefined;
    if (prompt()) {
      dismiss();
      error.set("");
    } else if (page()) navigate("", previous);
    else p.hide();
  }
  effect(() => {
    if (!p.visible && prompt()?.result.kind === "confirm") untracked(back);
  });
  effect(() => {
    if (!p.reset) return;
    untracked(() => { hiddenOverride.set(undefined); navigate(""); });
  });
  const hide = () => p.hide(true);
  function view(id: string) {
    if (id === "bip.settings") return p.settings();
    if (id === "files.settings") return p.settings("files");
    if (id === "clipboard.settings") return p.settings("clipboard");
    if (id === "keep-awake.settings") return p.settings("keep_awake");
    if (["widgets", "links", "hotkeys", "island", "switcher"].includes(id)) return p.settings(id);
    if (id === "cleaning.start") return p.clean();
    navigate(id);
  }

  async function run(row: ResultRow | undefined, action = row?.actions[0], args: string[] = [], token?: string) {
    if (!row || !action || running) return;
    const request = running = {};
    error.set("");
    const input = page() === "web.search" ? `web ${query()}` : query();
    try {
      if (action === "quit") return quit();
      if (action === "view") return view(row.id);
      if (action === "insert") return navigate("", row.target);
      if (["start", "stop", "extend", "toggle"].includes(action)) {
        await runPower(action, row.target || undefined);
        if (running !== request) return;
        hide();
        return hud.set(`Keep Awake · ${power().label}`);
      }
      if (action === "extension") {
        const text = await Extensions.invoke(`action:${row.id.slice(4)}`, "");
        if (running !== request) return;
        hide();
        if (typeof text === "string") hud.set(text);
        return;
      }
      if (action === "assign") return p.settings("hotkeys", row);
      if (action === "fill") return navigate("", `${row.id.slice(5)} `);
      if (action === "save-link" || action === "edit-link") return p.settings("links", row);
      if (action === "duplicate-link") return p.settings("links", { ...row, id: `duplicate:${row.id.slice(5)}` });
      if (action === "hidden") return toggleHidden();
      if (action === "history") return navigate("calc.history");
      if (action === "rates") {
        await Bip.rates(true);
        return revision.update(n => n + 1);
      }
      if (row.id === "calc") await Bip.remember(input, row.target);
      if (action === "use") return navigate("", row.target);
      if (action === "swap") return navigate("", Bip.calculationText(input, row.target, action));
      if (["copy", "paste", "unformatted", "equation", "path", "name", "bundle", "deeplink"].includes(action)) {
        const text = action === "name" ? row.label : action === "bundle" ? row.id :
          action === "unformatted" ? Bip.calculationText(input, row.target, action) :
          action === "equation" ? `${input} = ${row.target}` :
          action === "deeplink" ? `bip://run/${encodeURIComponent(row.id)}` : row.target;
        const warning = await Bip.write(text, action === "paste");
        if (warning) return error.set(warning);
      } else {
        const result = (action === "run" ? await Bip.runCommand(row.id, input, args, output => {
          if (running === request) prompt.set({ row, action, args, result: { kind: "running", output } });
        }, token) : await Bip.perform(row.id, input, action, page() === "files.search", hidden(), args, token)) as Outcome | null;
        if (running !== request) return;
        if (result?.kind === "done" && result.mode === "hud") {
          prompt.set(undefined);
          hide();
          return hud.set(result.output || "Finished");
        }
        if (result && (result.kind !== "done" || result.mode !== "silent")) {
          return prompt.set({ row, action, result, args });
        }
        prompt.set(undefined);
        if (["favorite", "unfavorite", "move-up", "move-down", "forget", "exclude", "duplicate", "trash", "delete-link"].includes(action)) {
          await refresh("state");
          return revision.update(n => n + 1);
        }
      }
      hide();
    } catch (e) {
      if (running !== request) return;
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
  p.connect((row, args) => { navigate(""); void run(row, undefined, args); }, text => navigate("", text));
  keymap.bind("mod+,", () => p.settings(), { when: "always" });
  const extensions = computed(() => page() === "extensions" || page().startsWith("ext:"));
  effect(() => { if (extensions()) keymap.bind("escape", back, { when: "always" }); });
  return <Surface>
    <If when={!prompt()}>
      <Each of={searching() ? [page()] : []}>{id =>
        <Search page={id()} query={query()} set={query.set} revision={revision()} hidden={hidden()}
          toggleHidden={toggleHidden} visible={p.visible} back={back} hide={hide} settings={p.settings} run={run} error={error()} fail={error.set} />
      }</Each>
      <If when={page() === "clipboard.history"}>
        <History back={back} hide={hide} settings={() => p.settings("clipboard")} />
      </If>
      <If when={page() === "emoji"}><Emoji back={back} hide={hide} settings={() => p.settings()} /></If>
      <If when={page() === "mixer"}><Mixer back={back} /></If>
      <If when={extensions()}>
        <View class="flex-row h-12 items-center gap-3 px-3 border-b border-border">
          <Control id="back" label="‹ Back" press={back} />
          <Text class="text-foreground font-medium">{Bip.find(page())?.label}</Text>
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
