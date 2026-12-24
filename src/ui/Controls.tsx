import { Text, View, type InputRef, type JSX } from "nsh";
import { Button, Input, Switch } from "nsh/base";

export function Control(p: { id: string; label: string; subject?: string; press: () => void; selected?: boolean; disabled?: boolean; wide?: boolean }) {
  return <Button testID={p.id} accessibilityLabel={p.subject ? `${p.label} ${p.subject}` : p.label}
    onPress={p.press} disabled={p.disabled} selected={p.selected}
    class={`flex-row items-center h-7 px-2 border border-border focus-visible:bg-accent disabled:opacity-50 ${p.wide ? "justify-start" : "justify-center"} ${p.selected ? "bg-accent" : "bg-background"}`}>
    <Text class="text-[12px] line-clamp-1 text-foreground">{p.label}</Text>
  </Button>;
}

export function Field(p: {
  id: string; label: string; value: string; set: (value: string) => void; submit?: () => void; focus?: boolean;
  example?: string; inputRef?: (input: InputRef) => void; invalid?: boolean;
}) {
  const input = <Input testID={p.id} accessibilityLabel={p.label} placeholder={p.example ?? p.label} autoFocus={p.focus}
    ref={ref => p.inputRef?.(ref)} accessibilityState={{ invalid: p.invalid }}
    value={p.value} onChange={e => p.set(e.value)} onSubmit={() => p.submit?.()}
    class={`${p.example == null ? "flex-1" : ""} h-7 bg-background px-2 text-[12px] text-foreground placeholder:text-muted-foreground border border-border`} />;
  if (p.example == null) return input;
  return <View class="flex-1 gap-1">
    <Text class="text-[11px] text-muted-foreground">{p.label}</Text>
    {input}
  </View>;
}

export function Option(p: { title: string; path?: boolean; note?: string; children?: JSX.Element }) {
  return <View class="flex-row items-center min-h-11 gap-2 border-b border-border py-2">
    <View class="flex-1 gap-0.5">
      <Text class="text-[13px] text-foreground"
        style={p.path ? { numberOfLines: 1, textOverflow: "ellipsis-middle" } : undefined}>{p.title}</Text>
      <If when={p.note}><Text class="text-[11px] text-muted-foreground">{p.note}</Text></If>
    </View>
    {p.children}
  </View>;
}

export function Toggle(p: { id: string; label: string; checked: boolean; set: (v: boolean) => void }) {
  return <Switch testID={p.id} accessibilityLabel={p.label} checked={p.checked} onChange={e => p.set(e.checked)}
    trackClass="w-9 h-5 p-0.5 flex-row border border-border bg-keycap checked:bg-primary checked:justify-end"
    thumbClass="size-3.5 bg-background" />;
}

export function Choices(p: { id: string; options: Record<string, string>; value: string; set: (key: string) => void }) {
  return <View class="flex-row items-center gap-1">
    <Each of={Object.keys(p.options)}>{key => <Control id={`${p.id}-${key()}`} label={p.options[key()]}
      press={() => p.set(key())} selected={p.value === key()} />}</Each>
  </View>;
}
