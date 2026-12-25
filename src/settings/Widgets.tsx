import { Text, View } from "nsh";
import { fitCards } from "../state/cards";
import { defaultWidgets, guests, message, profile, save, widgets } from "../state/profile";
import { Choices, Control, Option, Toggle } from "../ui/Controls";
import { cardSurface } from "../ui/tokens";

const values = () => profile()?.values;
const widgetId = (card: string) => card.slice(0, card.lastIndexOf(":"));
const overridePath = (key: string) => {
  const src = profile()?.sources?.[key];
  return src && src !== "config.toml" ? `~/.config/bip/${src}` : undefined;
};

function extensionCards(surface: "launcher" | "island") {
  return guests().flatMap(e => e[surface].map(id => ({
    id, title: e[surface].length === 1 ? e.title : `${e.title} · ${id.split("/")[1]}`,
  })));
}

export function WidgetPlacement(p: { surface: "launcher" | "island" }) {
  const placed = () => p.surface === "island" ? values()?.island?.widgets ?? [] : widgets().flat().map(widgetId);
  function place(id: string, add: boolean) {
    if (p.surface === "island") return save("island", "widgets", add ? [...placed(), id] : placed().filter(c => c !== id));
    const rows = [...widgets()];
    let i = rows.findIndex(row => add ? row.length < 4 : row.some(c => widgetId(c) === id));
    if (i === -1) {
      if (!add) return;
      if (rows.length === 2) return message.set("Remove a widget first. Both rows are full.");
      i = rows.length;
    }
    const cards = (rows[i] ?? []).map(widgetId).filter(c => c !== id);
    if (add) cards.push(id);
    rows[i] = fitCards(cards);
    return save("launcher", "widgets", rows.filter(row => row.length));
  }
  return (
    <>
      <If when={p.surface === "launcher"}>
        <Option title="Keep Awake" note="Start or stop a session from the launcher.">
          <Toggle id="card-keep-awake" label="Keep Awake" checked={placed().includes("keep-awake")} set={add => place("keep-awake", add)} />
        </Option>
      </If>
      <Each of={extensionCards(p.surface)} key={o => o.id}>
        {card => (
          <Option title={card().title} note="Extension widget">
            <Toggle id={`card-${card().id}`} label={card().title} checked={placed().includes(card().id)} set={add => place(card().id, add)} />
          </Option>
        )}
      </Each>
    </>
  );
}

export function Cards() {
  const options: Record<string, string[][]> = {
    Default: defaultWidgets,
    Both: [["ai-usage/limits:6", "now-playing:6"]],
    Stacked: [["ai-usage/limits:12"], ["now-playing:12"]],
    Limits: [["ai-usage/limits:12"]],
    Music: [["now-playing:12"]],
  };
  const labels = Object.fromEntries(Object.keys(options).map(k => [k, k === "Both" ? "Limits + Music" : k]));
  const chosen = () => Object.keys(options).find(k => JSON.stringify(options[k]) === JSON.stringify(widgets())) ?? "";
  const hidden = () => !!values()?.launcher?.widgets_hidden;
  function title(id: string) {
    if (id === "ai-usage/limits") return "AI limits";
    if (id === "keep-awake") return "Keep Awake";
    if (id === "now-playing") return "Now playing";
    return extensionCards("launcher").find(card => card.id === id)?.title ?? id;
  }
  return (
    <View class="gap-3.5">
      <View class={`${cardSurface} px-4 py-2 gap-3`}>
        <Option
          title="Widget layout"
          note={hidden() ? "Hidden. Your layout is saved." : "Cards appear when the search field is empty."}
          configPath={overridePath("launcher.widgets")}
        >
          <Toggle
            id="show-widgets"
            label="Show widgets in the launcher"
            checked={!hidden()}
            set={show => save("launcher", "widgets_hidden", !show)}
          />
        </Option>
        <Choices id="layout" options={labels} value={chosen()} set={v => save("launcher", "widgets", options[v])} />
        <View class="gap-1.5 pb-1">
          <Each of={widgets()}>
            {row => (
              <View class="flex-row gap-2">
                <Each of={row()}>
                  {card => (
                    <View
                      style={{ flex: Number(card().split(":").at(-1)) }}
                      class="h-12 rounded-[9px] border border-divider bg-secondary items-center justify-center px-2"
                    >
                      <Text class="text-[12px] text-foreground line-clamp-1">{title(widgetId(card()))}</Text>
                    </View>
                  )}
                </Each>
              </View>
            )}
          </Each>
        </View>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <Option
          title="Read AI limits"
          note="Read Codex and Antigravity (Gemini) through their local tools."
          configPath={overridePath("launcher.usage")}
        >
          <Toggle id="usage" label="Read AI limits" checked={!!values()?.launcher?.usage} set={v => save("launcher", "usage", v)} />
        </Option>
        <If when={widgets()[0]?.length === 2}>
          <Option title="Card order">
            <Control
              id="swap"
              label="Swap cards"
              press={() => save("launcher", "widgets", [[...widgets()[0]].reverse(), ...widgets().slice(1)])}
            />
          </Option>
        </If>
        <WidgetPlacement surface="launcher" />
      </View>
    </View>
  );
}
