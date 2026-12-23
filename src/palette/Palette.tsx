import { Text, View, computed, effect, keymap, signal, untracked } from "nsh";
import { Bip, type ResultRow } from "bip-native";
import { ExtensionView, ManageExtensions } from "../features/extensions";
import { profile, quit, refresh } from "../state/profile";
import { Surface } from "../ui";
import { Control } from "../ui/Controls";
import { History } from "../ui/History";
import { Emoji } from "../ui/Emoji";
import { Mixer } from "../ui/Mixer";
import { Search } from "./Search";
import { Prompt, type Outcome } from "./Prompt";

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
  let running = false;

  function navigate(id: string, value = "") {
    if (!page() && id) previous = query();
    page.set(id);
    query.set(value);
    prompt.set(undefined);
    error.set("");
    revision.update(n => n + 1);
  }
  function back() {
    if (prompt()) prompt.set(undefined);
    else if (page()) navigate("", previous);
    else p.hide();
  }
  effect(() => {
    if (!p.reset) return;
    untracked(() => { hiddenOverride.set(undefined); navigate(""); });
  });
  const hide = () => p.hide(true);
  function view(id: string) {
    if (id === "bip.settings") return p.settings();
    if (["widgets", "links", "hotkeys", "island", "switcher"].includes(id)) return p.settings(id);
    if (id === "cleaning.start") return p.clean();
    navigate(id);
  }

  async function run(row: ResultRow | undefined, action = row?.actions[0], args: string[] = [], token?: string) {
    if (!row || !action || running) return;
    running = true;
    error.set("");
    const input = page() === "web.search" ? `web ${query()}` : query();
    try {
      if (action === "quit") return quit();
      if (action === "view") return view(row.id);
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
      if (["copy", "paste", "equation", "path", "name", "bundle", "deeplink"].includes(action)) {
        const text = action === "name" ? row.label : action === "bundle" ? row.id :
          action === "equation" ? `${input} = ${row.target}` :
          action === "deeplink" ? `bip://run/${encodeURIComponent(row.id)}` : row.target;
        const warning = await Bip.write(text, action === "paste");
        if (warning) return error.set(warning);
      } else {
        const result = await Bip.perform(row.id, input, action, page() === "files.search", hidden(), args, token) as Outcome | null;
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
      error.set(String(e));
    } finally {
      running = false;
    }
  }
  p.connect((row, args) => { navigate(""); void run(row, undefined, args); }, text => navigate("", text));
  keymap.bind("mod+,", () => p.settings(), { when: "always" });
  const extensions = computed(() => page() === "extensions" || page().startsWith("ext:"));
  effect(() => { if (extensions()) keymap.bind("escape", back, { when: "always" }); });
  return <Surface>
    <If when={!prompt()}>
      <If when={searching()}>
        <Search page={page()} query={query()} set={query.set} revision={revision()} hidden={hidden()}
          toggleHidden={toggleHidden} visible={p.visible} back={back} hide={hide} settings={p.settings} run={run} error={error()} fail={error.set} />
      </If>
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
          <ManageExtensions onOpen={view} onChange={() => refresh("extensions")} />
        </If>
      </If>
    </If>
    <If when={prompt()}>{task =>
      <Prompt title={task().row.label} result={task().result} error={error()} back={back}
        submit={(args, token) => run(task().row, task().action, args ?? task().args, token)} />}
    </If>
  </Surface>;
}
