import { Scroll, Text, View, keymap } from "nsh";
import { Window } from "nsh/desktop";
import { Bip, type ResultRow } from "bip-native";
import { Control, Icon } from "../ui";
import { frosted } from "../ui/glass";
import { cardSurface, dialogSurface, dividerLine } from "../ui/tokens";

type Link = { kind: "search"; text: string } | { kind: "run"; row: ResultRow; args: string[] };
type Question = { kind: "confirm"; token: string; message: string };
type Choice = "cancel" | "once" | "always";

// A native three-button alert has no Return equivalent on macOS. Bind it in
// this window only, even when a different button has keyboard focus.
function QuestionBody(p: { message: string; choose: (choice: Choice) => void }) {
  const cancel = () => p.choose("cancel");
  keymap.bind("enter", cancel, { when: "always", forFocus: true });
  keymap.bind("escape", cancel, { when: "always", forFocus: true });
  return <View role="alertdialog" accessibilityLabel="Open this Bip link?" testID="link-prompt"
    style={frosted()} class={`flex-1 ${dialogSurface} p-4 gap-3`}>
    <View class="flex-row items-center gap-2">
      <Icon name="link" size={16} tone="primary" />
      <Text role="header" class="flex-1 text-[14px] font-medium text-popover-foreground">Open this Bip link?</Text>
    </View>
    <View class={dividerLine} />
    <Scroll class={`flex-1 ${cardSurface} p-3`} testID="link-details" accessibilityLabel="Command and input">
      <Text style={{ userSelect: "text" }} class="text-[13px] text-foreground">{p.message}</Text>
    </Scroll>
    <Text class="text-[11px] text-muted-foreground">Always Allow applies only to this command and exact input.</Text>
    <View class="flex-row items-center gap-2">
      <Control id="link-cancel" label="Cancel" press={cancel} selected />
      <View class="flex-1" />
      <Control id="link-once" label="Run Once" press={() => p.choose("once")} />
      <Control id="link-always" label="Always Allow" press={() => p.choose("always")} />
    </View>
  </View>;
}

function ask(message: string) {
  return new Promise<Choice>(resolve => {
    let answer: Choice | undefined;
    const choose = (choice: Choice) => {
      answer ??= choice;
      win.close();
    };
    const win = Window.open(() => <QuestionBody message={message} choose={choose} />, {
      id: "link", title: "Open this Bip link?", kind: "popup", frame: "none", transparent: true,
      defaultPosition: "center", defaultSize: { width: 420, height: 244 },
      closeOnBlur: true, closeOnEscape: true, closeOnPress: true,
    });
    win.on("close", () => resolve(answer ?? "cancel"));
    win.focus();
  });
}

// Never replace the question under a click with a newer link.
let active = false;
export async function openLink(url: string): Promise<Link | null> {
  if (active) return null;
  active = true;
  try {
    const result = await Bip.link(url, "check") as Link | Question;
    if (result.kind !== "confirm") return result;
    const choice = await ask(result.message);
    if (choice === "cancel") {
      await Bip.link(url, `cancel:${result.token}`).catch(() => null);
      return null;
    }
    return await Bip.link(url, `${choice}:${result.token}`) as Link | null;
  } finally {
    active = false;
  }
}
