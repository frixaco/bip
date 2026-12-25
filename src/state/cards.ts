import { profile, save, widgets } from "./profile";

const name = (card: string) => card.slice(0, card.lastIndexOf(":"));
const span = (card: string) => Number(card.slice(card.lastIndexOf(":") + 1));
const clampSpan = (cols: number) => Math.max(3, Math.min(12, Math.round(cols)));

export type CardAction = { id: string; label: string; shortcut?: string; run: () => void };

export type GridTile = { id: string; span: number };

export function parseGridRows(rows: readonly (readonly string[])[]): GridTile[][] {
  return rows
    .map(row =>
      row
        .map(spec => {
          const split = spec.lastIndexOf(":");
          if (split <= 0) return null;
          const id = spec.slice(0, split);
          const cols = clampSpan(Number(spec.slice(split + 1)) || 6);
          return { id, span: cols };
        })
        .filter((tile): tile is GridTile => tile !== null),
    )
    .filter(row => row.length > 0);
}

export function serializeGridRows(rows: readonly (readonly GridTile[])[]): string[][] {
  return rows
    .filter(row => row.length > 0)
    .map(row => row.map(tile => `${tile.id}:${clampSpan(tile.span)}`));
}

export function fitCards(ids: string[]) {
  if (ids.length === 0) return [];
  if (ids.length === 2 && ids.includes("ai-usage/limits")) {
    return ids.map(id => `${id}:${id === "ai-usage/limits" ? 8 : 4}`);
  }
  const wide = ids.length === 3 && ids.includes("ai-usage/limits");
  return ids.map(id => `${id}:${wide ? (id === "ai-usage/limits" ? 6 : 3) : 12 / ids.length}`);
}

/**
 * Resize one tile in-place on a 12-column grid (min 3 cols per tile, row total <= 12).
 * - Last tile in a row expands/shrinks freely into open grid columns (3..=12 - prefix).
 * - Non-last tile slides its shared edge with its immediate right neighbor (first consuming
 *   any open row slack when growing, then transferring columns smoothly).
 */
export function resizeWidgetInRow(
  rows: readonly (readonly string[])[],
  rowIndex: number,
  cardIndex: number,
  targetSpan: number,
  options?: { borrowLeft?: boolean },
): string[][] {
  const parsed = parseGridRows(rows);
  const row = parsed[rowIndex];
  if (!row || cardIndex < 0 || cardIndex >= row.length) return serializeGridRows(parsed);

  const current = row[cardIndex].span;
  const desired = clampSpan(targetSpan);
  const delta = desired - current;
  if (delta === 0) return serializeGridRows(parsed);

  const total = row.reduce((acc, tile) => acc + tile.span, 0);

  if (cardIndex === row.length - 1 && !options?.borrowLeft) {
    const usedBefore = total - current;
    const maxAllowed = Math.max(3, 12 - usedBefore);
    row[cardIndex].span = Math.max(3, Math.min(maxAllowed, desired));
    return serializeGridRows(parsed);
  }

  if (delta > 0) {
    let remaining = delta;
    const slack = Math.max(0, 12 - total);
    const fromSlack = Math.min(remaining, slack);
    row[cardIndex].span += fromSlack;
    remaining -= fromSlack;

    for (let i = cardIndex + 1; i < row.length && remaining > 0; i++) {
      const canGive = Math.max(0, row[i].span - 3);
      const take = Math.min(remaining, canGive);
      row[i].span -= take;
      row[cardIndex].span += take;
      remaining -= take;
    }

    if (options?.borrowLeft) {
      for (let i = cardIndex - 1; i >= 0 && remaining > 0; i--) {
        const canGive = Math.max(0, row[i].span - 3);
        const take = Math.min(remaining, canGive);
        row[i].span -= take;
        row[cardIndex].span += take;
        remaining -= take;
      }
    }
  } else {
    const shrink = Math.min(-delta, Math.max(0, current - 3));
    row[cardIndex].span -= shrink;
    if (cardIndex + 1 < row.length) {
      row[cardIndex + 1].span += shrink;
    } else if (options?.borrowLeft && cardIndex > 0 && total === 12) {
      row[cardIndex - 1].span += shrink;
    }
  }

  return serializeGridRows(parsed);
}

/**
 * Continuous floating-point variant of resizeWidgetInRow used during live pointer
 * drags so the tile edge glides 1:1 with the cursor at 60fps before snapping on release.
 */
export function resizeRowContinuous(
  baseRow: readonly GridTile[],
  cardIndex: number,
  targetSpan: number,
): number[] {
  const spans = baseRow.map(tile => tile.span);
  if (cardIndex < 0 || cardIndex >= spans.length) return spans;

  const current = spans[cardIndex];
  const desired = Math.max(3, Math.min(12, targetSpan));
  const delta = desired - current;
  if (Math.abs(delta) < 1e-4) return spans;

  const total = spans.reduce((acc, s) => acc + s, 0);

  if (cardIndex === spans.length - 1) {
    const usedBefore = total - current;
    const maxAllowed = Math.max(3, 12 - usedBefore);
    spans[cardIndex] = Math.max(3, Math.min(maxAllowed, desired));
    return spans;
  }

  if (delta > 0) {
    let remaining = delta;
    const slack = Math.max(0, 12 - total);
    const fromSlack = Math.min(remaining, slack);
    spans[cardIndex] += fromSlack;
    remaining -= fromSlack;

    for (let i = cardIndex + 1; i < spans.length && remaining > 1e-4; i++) {
      const canGive = Math.max(0, spans[i] - 3);
      const take = Math.min(remaining, canGive);
      spans[i] -= take;
      spans[cardIndex] += take;
      remaining -= take;
    }
  } else {
    const shrink = Math.min(-delta, Math.max(0, current - 3));
    spans[cardIndex] -= shrink;
    spans[cardIndex + 1] += shrink;
  }

  return spans;
}

/**
 * Reorder a tile within its row or move it across rows (max 2 rows, max 4 tiles per row).
 */
export function moveWidget(
  rows: readonly (readonly string[])[],
  fromRow: number,
  fromCol: number,
  toRow: number,
  toCol: number,
): string[][] {
  const parsed = parseGridRows(rows).map(r => r.map(t => ({ ...t })));
  if (fromRow < 0 || fromRow >= parsed.length) return serializeGridRows(parsed);
  if (fromCol < 0 || fromCol >= parsed[fromRow].length) return serializeGridRows(parsed);
  if (toRow < 0 || toRow > 1) return serializeGridRows(parsed);

  const [moved] = parsed[fromRow].splice(fromCol, 1);

  if (fromRow === toRow) {
    const insertAt = Math.max(0, Math.min(parsed[toRow].length, toCol > fromCol ? toCol - 1 : toCol));
    parsed[toRow].splice(insertAt, 0, moved);
    return serializeGridRows(parsed);
  }

  if (toRow >= parsed.length) {
    parsed.push([moved]);
  } else {
    if (parsed[toRow].length >= 4) {
      // Destination row full: swap with target slot instead of failing silently.
      const swapIndex = Math.max(0, Math.min(parsed[toRow].length - 1, toCol));
      const displaced = parsed[toRow][swapIndex];
      parsed[toRow][swapIndex] = { id: moved.id, span: displaced.span };
      parsed[fromRow].splice(fromCol, 0, { id: displaced.id, span: moved.span });
      return serializeGridRows(parsed);
    }
    const insertAt = Math.max(0, Math.min(parsed[toRow].length, toCol));
    parsed[toRow].splice(insertAt, 0, moved);
    const destTotal = parsed[toRow].reduce((sum, tile) => sum + tile.span, 0);
    if (destTotal > 12) {
      const fitted = fitCards(parsed[toRow].map(tile => tile.id));
      parsed[toRow] = parseGridRows([fitted])[0];
    }
  }

  return serializeGridRows(parsed.filter(row => row.length > 0));
}

/**
 * Toggle a widget on or off in the 2-row 12-column launcher grid.
 * Returns null if both rows already contain 4 widgets.
 */
export function toggleWidget(
  rows: readonly (readonly string[])[],
  id: string,
  add: boolean,
  preferredSpan = 6,
): string[][] | null {
  const parsed = parseGridRows(rows).map(r => r.map(t => ({ ...t })));
  const existingRow = parsed.findIndex(row => row.some(tile => tile.id === id));

  if (!add) {
    if (existingRow === -1) return serializeGridRows(parsed);
    const remaining = parsed[existingRow].filter(tile => tile.id !== id);
    if (remaining.length === 0) {
      parsed.splice(existingRow, 1);
    } else {
      parsed[existingRow] = parseGridRows([fitCards(remaining.map(t => t.id))])[0];
    }
    return serializeGridRows(parsed);
  }

  if (existingRow !== -1) return serializeGridRows(parsed);

  const desired = clampSpan(preferredSpan);
  // 1. Place in an existing row with open columns if it fits without cramping.
  for (const row of parsed) {
    const used = row.reduce((sum, tile) => sum + tile.span, 0);
    if (row.length < 4 && 12 - used >= 3) {
      row.push({ id, span: Math.min(desired, 12 - used) });
      return serializeGridRows(parsed);
    }
  }
  // 2. Start Row 2 with the widget's preferred span.
  if (parsed.length < 2) {
    parsed.push([{ id, span: desired }]);
    return serializeGridRows(parsed);
  }
  // 3. Fit into the first row that has fewer than 4 tiles.
  const target = parsed.findIndex(row => row.length < 4);
  if (target === -1) return null;
  const nextIds = [...parsed[target].map(t => t.id), id];
  parsed[target] = parseGridRows([fitCards(nextIds)])[0];
  return serializeGridRows(parsed);
}

// Arrow navigation and Move Up/Down both follow the center of the source card.
export function columnAcross(row: string[], x: number, other: string[]) {
  const center = row.slice(0, x).reduce((sum, card) => sum + span(card), span(row[x]) / 2);
  let end = 0;
  return other.findIndex(card => (end += span(card)) >= center);
}

// Keep every row within twelve columns, including at the ends of a resize.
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
  const currentSpan = span(row[x]);
  const grow = resizeWidgetInRow(layout, y, x, currentSpan + 1, { borrowLeft: true });
  if (JSON.stringify(grow) !== JSON.stringify(layout)) {
    add("larger", "Make Larger", "mod+plus", grow, index);
  }
  const shrink = resizeWidgetInRow(layout, y, x, currentSpan - 1, { borrowLeft: true });
  if (JSON.stringify(shrink) !== JSON.stringify(layout)) {
    add("smaller", "Make Smaller", "mod+minus", shrink, index);
  }
  for (const step of [-1, 1]) {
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
    rows[1 - y][dest] = `${id}:${span(other[dest])}`;
    rows[y][x] = `${name(other[dest])}:${span(row[x])}`;
    add(y ? "up" : "down", y ? "Move Up" : "Move Down", y ? "alt+mod+up" : "alt+mod+down", rows, y ? dest : row.length + dest);
  }
  actions.push({ id: "settings", label: "Widget Settings", shortcut: "shift+mod+,", run: settings });
  const rest = row.filter((_, i) => i !== x);
  add("remove", "Remove Widget", "ctrl+x", replace(fitCards(rest.map(name))), -1);
  actions.push({ id: "hide-widgets", label: "Hide All Widgets", run: async () => {
    await save("launcher", "widgets_hidden", true);
    if (profile()?.values.launcher?.widgets_hidden) select(-1);
  } });
  return actions;
}
