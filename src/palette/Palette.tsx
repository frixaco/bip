import { Clipboard, computed, effect, keymap, signal } from "nsh";
import { Application } from "nsh/desktop";
import { Bip, type ResultRow } from "bip-native";
import { actions } from "../state/commands";
import { ActionPanel, Footer, Results, Surface, type CommandRef } from "../ui";

export function Palette(p: { hide: (clean?: boolean) => void; reset: number; unavailable: boolean }) {
  let field: CommandRef | undefined;
  const ready = signal(false);
  const query = signal("");
  const revision = signal(0);
  const highlight = signal<string | null>(null);
  const panel = signal(false);
  const error = signal("");
  let running = false;

  Bip.start().then(() => ready.set(true), e => error.set(String(e)));
  const rows = computed(() => {
    revision();
    return ready() ? Bip.search(query()) : [];
  });
  const selected = computed(() => rows().find(r => r.id === highlight()) ?? rows()[0]);
  const choices = computed(() => actions(selected()?.actions ?? []));

  function close() {
    panel.set(false);
    field?.focus();
  }

  function change(value: string) {
    query.set(value);
    highlight.set(null);
    error.set("");
  }

  effect(() => {
    if (p.reset) {
      change("");
      revision.update(n => n + 1);
      close();
    }
  });

  async function run(item: ResultRow | undefined, action = item?.actions[0]) {
    if (!item || !action || running) return;
    running = true;
    try {
      close();
      if (action === "quit") return Application.quit();
      if (action === "use") return change(item.target);
      if (["open", "reveal", "favorite", "unfavorite"].includes(action)) {
        await Bip.perform(item.id, query(), action);
        if (action === "favorite" || action === "unfavorite") {
          revision.update(n => n + 1);
          return;
        }
      } else {
        const text = action === "name" ? item.label : action === "bundle" ? item.id
          : action === "equation" ? `${query()} = ${item.target}` : item.target;
        if (await Clipboard.writeText(text) === "failed") throw Error("Could not copy");
      }
      p.hide(true);
    } catch (e) {
      error.set(String(e));
    } finally {
      running = false;
    }
  }

  function toggle() {
    if (panel()) close();
    else if (choices().length) panel.set(true);
  }

  keymap.bind("mod+k", toggle, { when: "always" });
  effect(() => {
    for (const choice of choices().slice(1)) {
      if (choice.shortcut) keymap.bind(choice.shortcut, () => run(selected(), choice.id), { when: "always" });
    }
  });

  return (
    <Surface>
      <Results ref={ref => field = ref} loading={!ready()} query={query()}
        items={rows().map(r => ({ id: r.id, label: r.label, group: r.group, keywords: [r.kind],
          checked: r.actions.includes("unfavorite"), disabled: !r.actions.length }))}
        onQueryChange={e => change(e.query)} onHighlightChange={e => highlight.set(e.highlighted)}
        onSelect={e => run(rows().find(r => r.id === e.id))} onCancel={() => p.hide()} />
      <Footer primary={choices()[0]?.label} onRun={() => run(selected())} onActions={toggle}
        message={error() || (p.unavailable ? "⌃⌥Space unavailable" : !ready() ? "Loading apps…" : "")} />
      <If when={panel()}>
        <ActionPanel items={choices()} close={close} run={id => run(selected(), id)} />
      </If>
    </Surface>
  );
}
