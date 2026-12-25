import { profile, save, widgets } from "./profile";

const name = (card: string) => card.slice(0, card.lastIndexOf(":"));
const span = (card: string) => Number(card.slice(card.lastIndexOf(":") + 1));

export type CardAction = { id: string; label: string; shortcut?: string; run: () => void };

export function fitCards(ids: string[]) {
  if (ids.length === 2 && ids.includes("ai-usage/limits")) {
    return ids.map(id => `${id}:${id === "ai-usage/limits" ? 8 : 4}`);
  }
  const wide = ids.length === 3 && ids.includes("ai-usage/limits");
  return ids.map(id => `${id}:${wide ? (id === "ai-usage/limits" ? 6 : 3) : 12 / ids.length}`);
}

// Arrow navigation and Move Up/Down both follow the center of the source card.
export function columnAcross(row: string[], x: number, other: string[]) {
  const center = row.slice(0, x).reduce((sum, card) => sum + span(card), span(row[x]) / 2);
  let end = 0;
  return other.findIndex(card => (end += span(card)) >= center);
}

// Keep every row at twelve columns, including at the ends of a resize.
export function cardActions(layout: string[][], index: number, select: (index: number) => void,
  controls: (id: string) => CardAction[], settings: () => void) {
  const y = index < layout[0].length ? 0 : 1;
  const x = index - (y ? layout[0].length : 0);
  const row = layout[y];
  const id = name(row[x]);
  const actions = controls(id);
  function add(action: string, label: string, shortcut: string | undefined, rows: string[][], next: number) {
    actions.push({ id: action, label, shortcut, run: async () => {
      await save("launcher", "widgets", rows);
      // save reports errors in the footer and resolves even when nothing changed.
      if (JSON.stringify(widgets()) === JSON.stringify(rows)) select(next);
    } });
  }
  const replace = (cards: string[]) => layout.map((r, i) => i === y ? cards : r).filter(r => r.length);
  if (row.length === 2 || row.length === 3) {
    const sizes = row.length === 2 ? [3,4,6,8,9] : [3,4,6];
    for (const step of [1,-1]) {
      const size = sizes[sizes.indexOf(span(row[x])) + step];
      if (!size) continue;
      const widths = row.length === 2 ? [12 - size] : size === 3 ? [6,3] : size === 4 ? [4,4] : [3,3];
      widths.splice(x, 0, size);
      add(step > 0 ? "larger" : "smaller", step > 0 ? "Make Larger" : "Make Smaller",
        step > 0 ? "mod+plus" : "mod+minus", replace(row.map((c,i) => `${name(c)}:${widths[i]}`)), index);
    }
  }
  for (const step of [-1,1]) {
    if (row[x + step]) {
      const moved = [...row];
      [moved[x], moved[x + step]] = [moved[x + step], moved[x]];
      add(step < 0 ? "left" : "right", step < 0 ? "Move Left" : "Move Right",
        step < 0 ? "alt+mod+left" : "alt+mod+right", replace(moved), index + step);
    }
  }
  if (layout.length === 2) {
    const other = layout[1 - y];
    const dest = columnAcross(row, x, other);
    const rows = layout.map(r => [...r]);
    rows[1-y][dest] = `${id}:${span(other[dest])}`;
    rows[y][x] = `${name(other[dest])}:${span(row[x])}`;
    add(y ? "up" : "down", y ? "Move Up" : "Move Down", y ? "alt+mod+up" : "alt+mod+down", rows, y ? dest : row.length + dest);
  }
  actions.push({ id: "settings", label: "Widget Settings", shortcut: "shift+mod+,", run: settings });
  const rest = row.filter((_,i) => i !== x);
  add("remove", "Remove Widget", "ctrl+x", replace(fitCards(rest.map(name))), -1);
  actions.push({ id: "hide-widgets", label: "Hide All Widgets", run: async () => {
    await save("launcher", "widgets_hidden", true);
    if (profile()?.values.launcher?.widgets_hidden) select(-1);
  } });
  return actions;
}
