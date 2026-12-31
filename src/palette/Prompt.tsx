import { Scroll, Text, View, effect, keymap, linkedSignal, signal, type InputRef, type ScrollRef } from "nsh";
import { Window, displays } from "nsh/desktop";
import { Bip, type ResultRow } from "bip-native";
import { actions } from "../state/commands";
import { Control, Field, HudPill, Icon } from "../ui";
import { cardSurface, searchBar } from "../ui/tokens";

export const hud = signal("");

function hudOrigin(width: number) {
  const all = displays();
  let pt: { x: number; y: number } | null | undefined;
  try {
    pt = Bip.pointerLocation?.() as { x: number; y: number } | null | undefined;
  } catch {
    pt = null;
  }
  const screen = (pt && Number.isFinite(pt.x) && Number.isFinite(pt.y)
    ? all.find(d => {
      const { origin, size } = d.bounds;
      return pt!.x >= origin.x && pt!.x < origin.x + size.width &&
        pt!.y >= origin.y && pt!.y < origin.y + size.height;
    })
    : undefined) ?? all.find(d => d.primary) ?? all[0];
  const area = screen?.visibleBounds;
  return area
    ? {
      x: Math.round(area.origin.x + (area.size.width - width) / 2),
      y: Math.max(area.origin.y, Math.round(area.origin.y + area.size.height - 140)),
    }
    : "center" as const;
}

export function ScriptHud() {
  const width = 340;
  const origin = hudOrigin(width);
  effect(() => {
    hud();
    const next = hudOrigin(width);
    if (next !== "center") Window.get("hud")?.setBounds({ origin: next });
    const timer = setTimeout(() => hud.set(""), 2000);
    return () => clearTimeout(timer);
  });
  return <Window id="hud" title="Script Result" kind="popup" frame="none" transparent shadow={false}
    activate={false} focusable={false} pointerEvents="none" level="floating"
    defaultSize={{ width, height: 44 }} defaultPosition={origin}>
    <View class="flex-1 justify-center items-center px-2">
      <HudPill id="script-hud" message={hud()} icon="check" />
    </View>
  </Window>;
}

export type Outcome = { kind: "arguments"; labels: string[] } | { kind: "confirm"; message: string; token: string }
  | { kind: "running"; output: string }
  | { kind: "done"; mode: string; output: string };

export function Prompt(p: {
  row: ResultRow; action: string; result: Outcome; error: string; back: () => void; submit: (args?: string[], token?: string) => void;
}) {
  const labels = () => p.result.kind === "arguments" ? p.result.labels.slice(0, 3) : [];
  const args = linkedSignal(() => labels().map(() => ""));
  const fields: InputRef[] = [];
  let body: ScrollRef | undefined;
  const missing = () => args().findIndex(arg => !arg.trim());
  const send = () => {
    if (missing() < 0) p.submit(args());
    else fields[missing()]?.focus();
  };
  const running = () => p.result.kind === "running";
  const done = () => p.result.kind === "done";
  const confirming = () => p.result.kind === "confirm";
  const confirmLabel = () => {
    if (p.row.kind === "System Action") return p.row.label;
    if (p.row.kind === "Script") return "Allow and Run";
    if (p.action === "open-with") return "Open";
    return actions([p.action])[0]?.label.replace(/…$/, "") ?? "Continue";
  };
  const content = () => p.result.kind === "confirm" ? p.result.message :
    p.result.kind === "arguments" ? "" : p.result.output || (done() && !p.error ? "No output" : "");
  keymap.bind("escape", p.back, { when: "always" });
  effect(() => { if (done()) keymap.bind("enter", p.back, { when: "always" }); });
  effect(() => {
    if (p.result.kind === "running" && p.result.output) {
      body?.scrollToEnd?.({ animated: false });
    }
  });
  return <View class="flex-1">
    <View class={searchBar} desktop={{ windowDrag: true }}>
      <Icon
        name={confirming() ? "alert" : "terminal"}
        size={16}
        tone={p.error ? "destructive" : "secondary"}
      />
      <Text class="flex-1 text-[15px] font-medium text-foreground line-clamp-2">{p.row.label}</Text>
      <If when={running() || done()}>
        <Text class={p.error ? "text-[12px] font-medium text-destructive" : "text-[12px] text-muted-foreground"}>
          {running() ? "Running…" : p.error ? "Failed" : "Finished"}
        </Text>
      </If>
    </View>
    <View class={running() || done() ? "flex-1" : "flex-1 justify-center w-[492px] self-center"}>
      <Scroll ref={ref => body = ref} testID="prompt-body" accessibilityLabel={p.row.label}
        class={running() || done() ? `flex-1 m-4 ${cardSurface} p-3.5` : "max-h-[344px] px-5 pt-5"}
        contentClass="gap-3.5" keyboardShouldPersistTaps="always">
        <If when={content()}><Text style={{ userSelect: "text" }} class="text-[13px] text-foreground">{content()}</Text></If>
        <Each of={labels()} key="index">{(label, index) => <View class="flex-row">
          <Field id={`arg-${index()}`} label={label()} example="" value={args()[index()] ?? ""} focus={index() === 0}
            inputRef={ref => fields[index()] = ref} invalid={!!args()[index()] && !args()[index()].trim()}
            submit={() => index() + 1 < labels().length ? fields[index() + 1]?.focus() : send()}
            set={v => args.update(a => a.map((s, i) => i === index() ? v : s))} />
        </View>}</Each>
        <If when={p.error}>
          <Text style={{ userSelect: "text" }} class="text-destructive text-[12px]">{p.error.replace(/^Error: /, "")}</Text>
        </If>
      </Scroll>
      <View class={`flex-row items-center gap-2 px-5 pb-4 ${running() || done() ? "" : "pt-5"}`}>
        <Text class="flex-1 text-[12px] text-muted-foreground line-clamp-1">{running() ? "The script keeps running if you dismiss it." :
          missing() >= 0 ? `Required: ${labels()[missing()]}` : ""}</Text>
        <Control id="cancel" label={done() ? "Done" : running() ? "Dismiss" : "Cancel"} press={p.back} />
        <If when={p.result.kind === "confirm"}>
          <Control id="confirm" label={confirmLabel()} selected press={() => { if (p.result.kind === "confirm") p.submit(undefined, p.result.token); }} />
        </If>
        <If when={labels().length}><Control id="submit" label="Run" selected disabled={missing() >= 0} press={send} /></If>
      </View>
    </View>
  </View>;
}
