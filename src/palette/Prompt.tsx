import { Scroll, Text, View, effect, keymap, signal } from "nsh";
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
  const ready = () => args().every(arg => arg.length > 0);
  const send = () => { if (ready()) p.submit(args()); };
  keymap.bind("escape", p.back, { when: "always" });
  return <View class="flex-1 px-6 py-5 gap-3">
    <View class="flex-row items-center justify-between">
      <Text class="text-[18px] text-foreground font-semibold">{p.title}</Text>
      <If when={p.result.kind === "running"}><Text class="text-[13px] text-muted-foreground">Running…</Text></If>
    </View>
    <Scroll class="flex-1" keyboardShouldPersistTaps="always">
      <Text style={{ userSelect: "text" }} class="text-[14px] text-foreground">{p.result.kind === "confirm" ? p.result.message :
        p.result.kind === "running" ? p.result.output : p.result.kind === "done" ? p.result.output || (p.error ? "" : "Finished") : ""}</Text>
      <Each of={labels()}>{(label, index) => <View class="flex-row py-1">
        <Field id={`arg-${index()}`} label={label()} value={args()[index()]} focus={index() === 0} submit={send}
          set={v => args.update(a => a.map((s, i) => i === index() ? v : s))} />
      </View>}</Each>
    </Scroll>
    <If when={p.error}><Text class="text-destructive text-[13px]">{p.error}</Text></If>
    <View class="flex-row justify-end gap-2">
      <Control id="cancel" label={p.result.kind === "done" ? "Done" : p.result.kind === "running" ? "Dismiss" : "Cancel"} press={p.back} />
      <If when={p.result.kind === "confirm"}>
        <Control id="confirm" label="Continue" press={() => { if (p.result.kind === "confirm") p.submit(undefined, p.result.token); }} />
      </If>
      <If when={labels().length}><Control id="submit" label="Run" disabled={!ready()} press={send} /></If>
    </View>
  </View>;
}
