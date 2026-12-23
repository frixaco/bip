import { Scroll, Text, View, keymap, signal } from "nsh";
import { Control, Field } from "../ui/Controls";

export type Outcome = { kind: "arguments"; labels: string[] } | { kind: "confirm"; message: string; token: string }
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
    <Text class="text-[18px] text-foreground font-semibold">{p.title}</Text>
    <Scroll class="flex-1" keyboardShouldPersistTaps="always">
      <Text style={{ userSelect: "text" }} class="text-[14px] text-foreground">{p.result.kind === "confirm" ? p.result.message :
        p.result.kind === "done" ? p.result.output || "Finished" : ""}</Text>
      <Each of={labels()}>{(label, index) => <View class="flex-row py-1">
        <Field id={`arg-${index()}`} label={label()} value={args()[index()]} focus={index() === 0} submit={send}
          set={v => args.update(a => a.map((s, i) => i === index() ? v : s))} />
      </View>}</Each>
    </Scroll>
    <If when={p.error}><Text class="text-destructive text-[13px]">{p.error}</Text></If>
    <View class="flex-row justify-end gap-2">
      <Control id="cancel" label={p.result.kind === "done" ? "Done" : "Cancel"} press={p.back} />
      <If when={p.result.kind === "confirm"}>
        <Control id="confirm" label="Continue" press={() => { if (p.result.kind === "confirm") p.submit(undefined, p.result.token); }} />
      </If>
      <If when={labels().length}><Control id="submit" label="Run" disabled={!ready()} press={send} /></If>
    </View>
  </View>;
}
