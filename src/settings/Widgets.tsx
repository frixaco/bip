import { Text, View, cleanup, computed, signal } from "nsh";
import { currentWindow } from "nsh/desktop";
import {
  moveWidget,
  parseGridRows,
  resizeRowContinuous,
  resizeWidgetInRow,
  toggleWidget,
  type GridTile,
} from "../state/cards";
import { extensionWidgets, message, profile, save, widgets } from "../state/profile";
import { Icon, Toggle, type IconName } from "../ui";
import { cardSurface } from "../ui/tokens";

type DragPayload = {
  type: "widget-tile";
  id: string;
  rowIndex: number;
  colIndex: number;
};

type ResizeSession = {
  id: string;
  rowIndex: number;
  cardIndex: number;
  startX: number;
  startSpan: number;
  baseRows: string[][];
  baseRow: GridTile[];
  currentTarget: number;
  liveSpans: number[];
};

type CatalogWidget = {
  id: string;
  title: string;
  sourceTitle: string;
  subtitle: string;
  icon: IconName;
  accent: boolean;
  span: number;
};

function isWidgetDrag(value: unknown): value is DragPayload {
  return (
    typeof value === "object"
    && value !== null
    && (value as { type?: unknown }).type === "widget-tile"
    && typeof (value as { id?: unknown }).id === "string"
  );
}

function widgetMeta(id: string): Omit<CatalogWidget, "id"> {
  if (id === "keep-awake") {
    return {
      title: "Keep Awake",
      sourceTitle: "Built-in",
      subtitle: "Sleep prevention timer",
      icon: "coffee",
      accent: true,
      span: 4,
    };
  }
  if (id === "ai-usage/limits") {
    return {
      title: "AI Limits",
      sourceTitle: "AI Usage",
      subtitle: "Codex & Antigravity quotas",
      icon: "gauge",
      accent: true,
      span: 8,
    };
  }
  if (id === "amp/threads") {
    return {
      title: "Amp Threads",
      sourceTitle: "Amp",
      subtitle: "Live agent threads",
      icon: "bolt",
      accent: false,
      span: 6,
    };
  }
  const ext = extensionWidgets("launcher").find(w => w.id === id);
  return {
    title: ext?.title ?? id,
    sourceTitle: ext?.extensionTitle ?? "Extension",
    subtitle: ext ? `${ext.extensionTitle} widget` : "Extension widget",
    icon: "puzzle",
    accent: false,
    span: ext?.launcherSpan ?? 6,
  };
}

export function WidgetsHeaderAction() {
  const hidden = () => !!profile()?.values?.launcher?.widgets_hidden;
  return (
    <Toggle
      id="show-widgets"
      label="Show widgets in the launcher"
      checked={!hidden()}
      set={show => void save("launcher", "widgets_hidden", !show)}
    />
  );
}

export function Cards() {
  const hidden = () => !!profile()?.values?.launcher?.widgets_hidden;
  const rowWidth = signal(620);
  const pendingRows = signal<string[][] | null>(null);
  const resizing = signal<ResizeSession | null>(null);
  const hoveredHandle = signal<string | null>(null);
  const hoveredTile = signal<string | null>(null);
  const dropHint = signal<{ rowIndex: number; colIndex: number; side: "before" | "after" } | null>(null);
  const draggingNewRow = signal(false);

  const effectiveRows = computed(() => pendingRows() ?? widgets());
  const grid = computed(() => parseGridRows(effectiveRows()));
  const placed = computed(() => grid().flat().map(tile => tile.id));

  const catalog = computed<CatalogWidget[]>(() => {
    const out: CatalogWidget[] = [];
    const seen = new Set<string>();
    const push = (id: string) => {
      if (seen.has(id)) return;
      seen.add(id);
      out.push({ id, ...widgetMeta(id) });
    };

    const extList = extensionWidgets("launcher");
    if (extList.some(w => w.id === "ai-usage/limits") || placed().includes("ai-usage/limits")) {
      push("ai-usage/limits");
    }
    push("keep-awake");
    for (const ext of extList) {
      push(ext.id);
    }
    for (const id of placed()) {
      if (id !== "now-playing") push(id);
    }
    return out;
  });

  let commitSeq = 0;

  async function commitRows(next: string[][]) {
    const seq = ++commitSeq;
    if (JSON.stringify(next) === JSON.stringify(widgets()) && pendingRows() === null) {
      return;
    }
    // Hold optimistic layout across async config persistence so tiles never flash back on release.
    pendingRows.set(next);
    try {
      await save("launcher", "widgets", next);
    } finally {
      if (seq === commitSeq) pendingRows.set(null);
    }
  }

  function onToggleWidget(id: string, add: boolean, preferredSpan: number) {
    const next = toggleWidget(effectiveRows(), id, add, preferredSpan);
    if (next === null) {
      message.set("Remove a widget first. Both rows are full.");
      return;
    }
    void commitRows(next);
  }

  function startResize(rowIndex: number, cardIndex: number, id: string, span: number, pageX: number) {
    if (resizing()?.id === id) return;
    const baseRows = effectiveRows().map(row => [...row]);
    const baseRow = parseGridRows(baseRows)[rowIndex] ?? [];
    resizing.set({
      id,
      rowIndex,
      cardIndex,
      startX: pageX,
      startSpan: span,
      baseRows,
      baseRow,
      currentTarget: span,
      liveSpans: baseRow.map(tile => tile.span),
    });
  }

  function moveResize(pageX: number) {
    const session = resizing();
    if (!session) return;
    const gapTotal = Math.max(0, session.baseRow.length - 1) * 8;
    const usable = Math.max(120, rowWidth() - gapTotal);
    const colWidth = usable / 12;
    const rawTarget = session.startSpan + (pageX - session.startX) / colWidth;
    const liveSpans = resizeRowContinuous(session.baseRow, session.cardIndex, rawTarget);
    resizing.set({ ...session, currentTarget: rawTarget, liveSpans });
  }

  function finishResize(commit: boolean) {
    const session = resizing();
    if (!session) return;
    const snapped = resizeWidgetInRow(
      session.baseRows,
      session.rowIndex,
      session.cardIndex,
      Math.round(session.currentTarget),
    );
    resizing.set(null);
    if (commit) void commitRows(snapped);
  }

  cleanup(currentWindow().on("focusChange", ({ focused }) => {
    if (!focused && resizing()) finishResize(true);
  }));

  function handleTileDrop(value: unknown, targetRow: number, targetCol: number, side: "before" | "after") {
    dropHint.set(null);
    draggingNewRow.set(false);
    if (!isWidgetDrag(value)) return;
    const insertCol = side === "after" ? targetCol + 1 : targetCol;
    const next = moveWidget(effectiveRows(), value.rowIndex, value.colIndex, targetRow, insertCol);
    void commitRows(next);
  }

  function handleNewRowDrop(value: unknown) {
    dropHint.set(null);
    draggingNewRow.set(false);
    if (!isWidgetDrag(value)) return;
    const next = moveWidget(effectiveRows(), value.rowIndex, value.colIndex, 1, 0);
    void commitRows(next);
  }

  return (
    <View
      testID="widgets-settings"
      onMouseMove={e => {
        if (!resizing()) return;
        if (e.pressedButton === "left") moveResize(e.pagePosition.x);
        else finishResize(true);
      }}
      onMouseUp={() => finishResize(true)}
      onMouseLeave={() => {
        if (resizing()) finishResize(true);
      }}
      class="gap-4"
    >
      <View
        testID="widgets-stage"
        role="region"
        accessibilityLabel="Widgets layout stage"
        class="relative gap-2"
      >
        <View
          onLayout={e => {
            if (e.bounds.size.width > 0) rowWidth.set(e.bounds.size.width);
          }}
          class="gap-2"
        >
          <If
            when={grid().length > 0}
            else={
              <View class="h-[68px] items-center justify-center">
                <Text class="text-[12px] text-muted-foreground">Toggle a widget below to place it on the grid</Text>
              </View>
            }
          >
            <Each of={grid().map((_, i) => i)} key={i => i}>
              {rowIndex => {
                const row = () => grid()[rowIndex()] ?? [];
                const activeSession = () => {
                  const s = resizing();
                  return s && s.rowIndex === rowIndex() ? s : null;
                };
                const spanAt = (colIdx: number, fallback: number) => {
                  const s = activeSession();
                  return s ? (s.liveSpans[colIdx] ?? fallback) : fallback;
                };
                const rowTotal = () =>
                  row().reduce((sum, tile, idx) => sum + spanAt(idx, tile.span), 0);
                const openCols = () => Math.max(0, 12 - rowTotal());

                return (
                  <View testID={`widgets-row-${rowIndex()}`} class="h-[68px] flex-row gap-2">
                    <Each of={row()} key={tile => tile.id}>
                      {(tile, colIndex) => {
                        const meta = () => widgetMeta(tile().id);
                        const flexSpan = () => spanAt(colIndex(), tile().span);
                        const isResizingThis = () => resizing()?.id === tile().id;
                        const isHovered = () => hoveredTile() === tile().id || hoveredHandle() === tile().id;
                        const isDropBefore = () =>
                          dropHint()?.rowIndex === rowIndex()
                          && dropHint()?.colIndex === colIndex()
                          && dropHint()?.side === "before";
                        const isDropAfter = () =>
                          dropHint()?.rowIndex === rowIndex()
                          && dropHint()?.colIndex === colIndex()
                          && dropHint()?.side === "after";

                        return (
                          <View
                            testID={`stage-tile-${tile().id}`}
                            style={{ flex: flexSpan() }}
                            canDrop={isWidgetDrag}
                            onMouseEnter={() => hoveredTile.set(tile().id)}
                            onMouseLeave={() => {
                              if (hoveredTile() === tile().id) hoveredTile.set(null);
                            }}
                            onDragOver={e => {
                              const side = e.x < e.width / 2 ? "before" : "after";
                              dropHint.set({ rowIndex: rowIndex(), colIndex: colIndex(), side });
                            }}
                            onDragLeave={() => {
                              if (dropHint()?.rowIndex === rowIndex() && dropHint()?.colIndex === colIndex()) {
                                dropHint.set(null);
                              }
                            }}
                            onDrop={e => {
                              const side = e.x < e.width / 2 ? "before" : "after";
                              handleTileDrop(e.value, rowIndex(), colIndex(), side);
                            }}
                            class={`relative min-w-0 flex-row rounded-[10px] border bg-popover overflow-hidden ${
                              isResizingThis() ? "border-primary" : "border-border"
                            }`}
                          >
                            {/* Clean title + extension title card body (drag to reorder) */}
                            <View
                              testID={`stage-tile-drag-${tile().id}`}
                              dragValue={{
                                type: "widget-tile",
                                id: tile().id,
                                rowIndex: rowIndex(),
                                colIndex: colIndex(),
                              } satisfies DragPayload}
                              dragPreview={
                                <View class="h-10 px-3 rounded-[10px] bg-popover border border-primary-border flex-row items-center gap-2">
                                  <Icon name={meta().icon} size={13} tone={meta().accent ? "primary" : "foreground"} />
                                  <Text class="text-[12px] font-medium text-foreground">{meta().title}</Text>
                                </View>
                              }
                              class="flex-1 min-w-0 flex-row items-center gap-2.5 pl-3 pr-1"
                            >
                              <View
                                class={`size-7 rounded-[7px] items-center justify-center ${
                                  meta().accent ? "bg-primary-soft" : "bg-secondary"
                                }`}
                              >
                                <Icon
                                  name={meta().icon}
                                  size={14}
                                  tone={meta().accent ? "primary" : "secondary"}
                                />
                              </View>
                              <View class="flex-1 min-w-0 gap-0.5">
                                <Text class="text-[13px] font-medium text-foreground line-clamp-1">
                                  {meta().title}
                                </Text>
                                <Text class="text-[11px] text-muted-foreground line-clamp-1">
                                  {meta().sourceTitle}
                                </Text>
                              </View>
                            </View>

                            {/* Drop insertion hairline */}
                            <If when={isDropBefore()}>
                              <View class="absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-full bg-primary" />
                            </If>
                            <If when={isDropAfter()}>
                              <View class="absolute right-0 top-1.5 bottom-1.5 w-[3px] rounded-full bg-primary" />
                            </If>

                            {/* Smooth continuous right-edge resize sash */}
                            <View
                              testID={`widget-resize-${tile().id}`}
                              accessibilityLabel={`Resize ${meta().title}`}
                              onMouseEnter={() => hoveredHandle.set(tile().id)}
                              onMouseLeave={() => {
                                if (hoveredHandle() === tile().id) hoveredHandle.set(null);
                              }}
                              onPressDown={e => {
                                startResize(rowIndex(), colIndex(), tile().id, tile().span, e.pagePosition.x);
                              }}
                              onStartShouldSetResponder={() => true}
                              onMoveShouldSetResponder={() => true}
                              onResponderTerminationRequest={() => false}
                              onResponderGrant={e => {
                                e.stopPropagation();
                                startResize(rowIndex(), colIndex(), tile().id, tile().span, e.pageX);
                                return true;
                              }}
                              onResponderMove={e => {
                                moveResize(e.pageX);
                              }}
                              onResponderRelease={() => finishResize(true)}
                              onResponderTerminate={() => finishResize(false)}
                              class="w-4 items-center justify-center"
                            >
                              <View
                                class={`w-[3px] rounded-full ${
                                  isResizingThis()
                                    ? "h-7 bg-primary"
                                    : isHovered()
                                      ? "h-6 bg-primary"
                                      : "h-4 bg-border"
                                }`}
                              />
                            </View>
                          </View>
                        );
                      }}
                    </Each>

                    <If when={openCols() > 0.01}>
                      <View style={{ flex: openCols() }} />
                    </If>
                  </View>
                );
              }}
            </Each>
          </If>

          <If when={grid().length === 1 && grid()[0].length > 1 && draggingNewRow()}>
            <View
              testID="widgets-row2-drop"
              canDrop={isWidgetDrag}
              onDragLeave={() => draggingNewRow.set(false)}
              onDrop={e => handleNewRowDrop(e.value)}
              class="h-12 rounded-[10px] border border-primary-border bg-primary-soft items-center justify-center"
            >
              <Text class="text-[11px] font-medium text-primary">Drop to start Row 2</Text>
            </View>
          </If>
        </View>

        <If when={grid().length === 1 && grid()[0].length > 1 && !draggingNewRow()}>
          <View
            testID="widgets-row2-drop"
            canDrop={isWidgetDrag}
            onDragEnter={() => draggingNewRow.set(true)}
            onDrop={e => handleNewRowDrop(e.value)}
            class="absolute left-2.5 right-2.5 bottom-0 h-3"
          />
        </If>
      </View>

      <If when={grid().length > 0}>
        <Text class="px-1 text-[12px] text-muted-foreground">
          {hidden() ? "Widgets are hidden in the launcher. You can still edit the layout here." : "Drag a widget to move it or drag its right edge to resize it."}
        </Text>
      </If>

      <View testID="widgets-list" class={`${cardSurface} overflow-hidden`}>
        <Each of={catalog()} key={item => item.id}>
          {(item, index) => (
            <View
              testID={`widget-row-${item().id}`}
              class={`h-[54px] px-3 flex-row items-center justify-between gap-3 ${
                index() === catalog().length - 1 ? "" : "border-b border-divider"
              }`}
            >
              <View class="flex-1 flex-row items-center gap-2.5 min-w-0">
                <View
                  class={`size-7 rounded-[8px] border items-center justify-center ${
                    item().accent
                      ? "bg-primary-soft border-primary-border"
                      : "bg-secondary border-divider"
                  }`}
                >
                  <Icon
                    name={item().icon}
                    size={15}
                    tone={item().accent ? "primary" : "secondary"}
                  />
                </View>
                <View class="flex-1 min-w-0 gap-0.5">
                  <Text class="text-[13px] font-medium text-foreground line-clamp-1">{item().title}</Text>
                  <Text class="text-[12px] text-muted-foreground line-clamp-1">{item().subtitle}</Text>
                </View>
              </View>
              <Toggle
                id={`card-${item().id}`}
                label={item().title}
                checked={placed().includes(item().id)}
                set={add => onToggleWidget(item().id, add, item().span)}
              />
            </View>
          )}
        </Each>
      </View>
    </View>
  );
}
