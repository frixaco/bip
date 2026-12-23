import { Text, View, type JSX } from "nsh";
import { Button, Input, Switch } from "nsh/base";

export function Control(p: {id: string; label: string; press: () => void; selected?: boolean; disabled?: boolean; wide?: boolean}) {
  return <Button testID={p.id} accessibilityLabel={p.label} onPress={p.press} disabled={p.disabled}
    class={`flex-row items-center h-[30px] rounded-lg px-2.5 focus-visible:bg-accent active:bg-accent disabled:opacity-50 ${p.wide ? "justify-start" : "justify-center"} ${p.selected ? "bg-accent" : p.wide ? "hover:bg-keycap" : "bg-keycap hover:bg-accent"}`}>
    <Text class={`text-[13px] line-clamp-1 font-medium ${p.selected ? "text-primary" : "text-foreground"}`}>{p.label}</Text>
  </Button>;
}

export function Field(p: {id: string; label: string; value: string; set: (value:string) => void; submit?: () => void; focus?: boolean}) {
  return <Input testID={p.id} accessibilityLabel={p.label} placeholder={p.label} autoFocus={p.focus}
    value={p.value} onChange={e => p.set(e.value)} onSubmit={() => p.submit?.()}
    class="flex-1 h-8 rounded-lg bg-veil px-2.5 text-[13px] text-foreground placeholder:text-muted-foreground border border-border focus:border-primary caret-primary" />;
}

export function Option(p: {title:string; note?:string; children?:JSX.Element}) {
  return <View class="flex-row items-center min-h-[55px] gap-2 border-b border-border py-2.5">
    <View class="flex-1 gap-1">
      <Text class="text-[14px] font-medium text-foreground">{p.title}</Text>
      <If when={p.note}><Text class="text-[12px] text-muted-foreground">{p.note}</Text></If>
    </View>
    {p.children}
  </View>;
}

export function Toggle(p:{id:string; label:string; checked:boolean; set:(v:boolean)=>void}) {
  return <Switch testID={p.id} accessibilityLabel={p.label} checked={p.checked} onChange={e=>p.set(e.checked)}
    trackClass="w-[36px] h-[22px] rounded-full p-[3px] flex-row bg-border checked:bg-primary checked:justify-end"
    thumbClass="size-4 rounded-full bg-popover" />;
}

export function Choices(p:{id:string; options:Record<string,string>; value:string; set:(key:string)=>void}) {
  return <View class="flex-row items-center gap-1">
    <Each of={Object.keys(p.options)}>{key => <Control id={`${p.id}-${key()}`} label={p.options[key()]}
      press={()=>p.set(key())} selected={p.value===key()} />}</Each>
  </View>;
}
