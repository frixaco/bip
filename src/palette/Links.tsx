import { Scroll, Text, View, keymap } from "nsh";
import { Window } from "nsh/desktop";
import { Bip, type ResultRow } from "bip-native";
import { Control } from "../ui/Controls";

type Link = { kind: "search"; text: string } | { kind: "run"; row: ResultRow; args: string[] };
type Question = { kind: "confirm"; token: string; message: string };
type Choice = "cancel" | "once" | "always";

// A native three-button alert has no Return equivalent on macOS. Bind it in
// this window only, even when a different button has keyboard focus.
function QuestionBody(p: { message: string; choose: (choice: Choice) => void }) {
  const cancel = () => p.choose("cancel");
  keymap.bind("enter", cancel, { when: "always", forFocus: true });
  return <View role="alertdialog" accessibilityLabel="Open this Bip link?" testID="link-prompt"
    class="flex-1 rounded-2xl bg-popover p-5 gap-3">
    <Text role="header" class="text-base text-foreground font-semibold">Open this Bip link?</Text>
    <Scroll class="flex-1" testID="link-details" accessibilityLabel="Command and input">
      <Text class="text-sm text-foreground">{p.message}</Text>
    </Scroll>
    <Text class="text-xs text-muted-foreground">Always Allow applies only to this command and exact input.</Text>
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
      id: "link", title: "Open this Bip link?", kind: "popup", defaultPosition: "center",
      defaultSize: { width: 420, height: 244 }, transparent: true, shadow: true,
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
    const approved = await Bip.link(url, `${choice}:${result.token}`) as Link | null;
    return choice === "cancel" ? null : approved;
  } finally {
    active = false;
  }
}
