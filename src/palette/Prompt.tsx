import { Scroll, Text, View, effect, keymap, signal, type InputRef } from "nsh";
import { Window, displays } from "nsh/desktop";
import { Control, Field } from "../ui/Controls";
import { Surface } from "../ui";

export const hud = signal("");

export function ScriptHud() {
  const area = displays()[0]?.visibleBounds;
  const width = 340;
  const origin = area ? { x: area.origin.x + (area.size.width - width) / 2, y: area.origin.y + area.size.height - 140 } : "center";
  effect(() => {
    hud();
    const timer = setTimeout(() => hud.set(""), 2000);
    return () => clearTimeout(timer);
  });
  return <Window id="hud" title="Script Result" kind="popup" transparent activate={false} focusable={false}
    pointerEvents="none" level="floating" defaultSize={{ width, height: 52 }} defaultPosition={origin}>
    <Surface><View class="flex-1 justify-center items-center px-4">
      <Text class="text-foreground font-medium text-[14px] line-clamp-1">{hud()}</Text>
    </View></Surface>
  </Window>;
}

export type Outcome = { kind: "arguments"; labels: string[] } | { kind: "confirm"; message: string; token: string }
  | { kind: "running"; output: string }
  | { kind: "done"; mode: string; output: string };

export function Prompt(p: {
  title: string; result: Outcome; error: string; back: () => void; submit: (args?: string[], token?: string) => void;
}) {
  const labels = () => p.result.kind === "arguments" ? p.result.labels : [];
  const args = signal(labels().map(() => ""));
  const fields: InputRef[] = [];
  const missing = () => args().findIndex(arg => !arg.trim());
  const send = () => {
    if (missing() < 0) p.submit(args());
    else fields[missing()]?.focus();
  };
  const running = () => p.result.kind === "running";
  const done = () => p.result.kind === "done";
  const content = () => p.result.kind === "confirm" ? p.result.message :
    p.result.kind === "arguments" ? "" : p.result.output || (done() && !p.error ? "No output" : "");
  keymap.bind("escape", p.back, { when: "always" });
  effect(() => { if (done()) keymap.bind("enter", p.back, { when: "always" }); });
  return <View class="flex-1 px-6 py-5 gap-3">
    <View class="flex-row items-center gap-3" desktop={{windowDrag:true}}>
      <Text class="flex-1 text-[18px] text-foreground font-semibold line-clamp-2">{p.title}</Text>
      <If when={running() || done()}>
        <Text class={p.error ? "text-[13px] text-destructive" : "text-[13px] text-muted-foreground"}>
          {running() ? "Running…" : p.error ? "Failed" : "Finished"}
        </Text>
      </If>
    </View>
    <Scroll testID="prompt-body" accessibilityLabel={p.title} class="flex-1" contentClass="pr-3 gap-3" fadingEdgeLength={12} keyboardShouldPersistTaps="always">
      <If when={content()}><Text style={{ userSelect: "text" }} class="text-[14px] text-foreground">{content()}</Text></If>
      <Each of={labels()} key="index">{(label, index) => <View class="flex-row">
        <Field id={`arg-${index()}`} label={label()} example="" value={args()[index()]} focus={index() === 0}
          inputRef={ref => fields[index()] = ref} invalid={!!args()[index()] && !args()[index()].trim()}
          submit={() => index() + 1 < fields.length ? fields[index() + 1].focus() : send()}
          set={v => args.update(a => a.map((s, i) => i === index() ? v : s))} />
      </View>}</Each>
      <If when={p.error}>
        <Text style={{ userSelect: "text" }} class="text-destructive text-[13px]">{p.error.replace(/^Error: /, "")}</Text>
      </If>
    </Scroll>
    <View class="flex-row items-center gap-2">
      <Text class="flex-1 text-[13px] text-muted-foreground line-clamp-1">{running() ? "The script keeps running if you dismiss it." :
        labels().length ? missing() < 0 ? "Press Return in the last field to run" : `Required: ${labels()[missing()]}` : ""}</Text>
      <Control id="cancel" label={done() ? "Done" : running() ? "Dismiss" : "Cancel"} press={p.back} />
      <If when={p.result.kind === "confirm"}>
        <Control id="confirm" label="Continue" press={() => { if (p.result.kind === "confirm") p.submit(undefined, p.result.token); }} />
      </If>
      <If when={labels().length}><Control id="submit" label="Run" disabled={missing() >= 0} press={send} /></If>
    </View>
  </View>;
}
