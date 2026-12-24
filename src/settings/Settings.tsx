import { Scroll, Text, View, keymap, resource, signal } from "nsh";
import { Window } from "nsh/desktop";
import { Bip } from "bip-native";
import { fitCards } from "../state/cards";
import { assignment, guests, message, profile, refresh, save, section, widgets } from "../state/profile";
import { Choices, Control, Field, Option, Toggle } from "../ui/Controls";
import { Surface } from "../ui";

const sections: Record<string,string> = {
  general: "General", widgets: "Widgets", files: "File Search", hotkeys: "Hotkeys & Aliases",
  links: "Quicklinks", clipboard: "Clipboard", island: "Dynamic Island", switcher: "App Switcher",
};
const source = (key:string) => profile()?.sources[key] ?? "Default";
const values = () => profile()?.values;
const open = (id:string) => Bip.provider(id).catch(e=>message.set(String(e)));

function General() {
  const currency = signal(values()?.calculator?.currency || profile()?.currency || "");
  const apply = () => save("calculator", "currency", currency().trim().toUpperCase() || null);
  const login = resource(() => Bip.login());
  const toggleLogin = async (value:boolean) => {
    try { await Bip.login(value); }
    catch (e) { message.set(String(e)); }
    login.refetch();
  };
  return <View>
    <Option title="Open Bip" note="Development shortcut">
      <Control id="go-hotkeys" label="⌃⌥Space" press={()=>section.set("hotkeys")} />
    </Option>
    <If when={login() && login() !== "Unavailable"}>
      <Option title="Start at login" note={login()==="RequiresApproval" ? "Allow Bip in System Settings → Login Items." : "Restart after a crash. Turning this off may quit Bip."}>
        <Toggle id="login" label="Start at login" checked={login()==="Enabled" || login()==="RequiresApproval"} set={toggleLogin} />
      </Option>
    </If>
    <Option title="Resume last search" note={source("launcher.reopen_within")}>
      <Choices id="resume" options={{"0s":"Never","30s":"30 sec","1m":"1 min"}}
        value={values()?.launcher?.reopen_within ?? "30s"} set={v=>save("launcher","reopen_within",v)} />
    </Option>
    <Option title="Web search" note={source("web_search.with")}>
      <Choices id="web" options={{google:"Google",claude:"Claude",chatgpt:"ChatGPT"}}
        value={values()?.web_search?.with ?? "google"} set={v=>save("web_search","with",v)} />
    </Option>
    <Option title="Currency" note={source("calculator.currency")}>
      <View class="w-[78px] flex-row"><Field id="currency" label="ISO code" value={currency()} set={currency.set} submit={apply}/></View>
      <Control id="apply-currency" label="Set" press={apply} />
    </Option>
    <Option title="Pause on headphone disconnect" note="Mute speakers until playback stops. Quit Vorssaint first.">
      <Toggle id="headphones" label="Pause on headphone disconnect" checked={!!profile()?.headphones?.enabled}
        set={v=>save("audio","pause_on_disconnect",v)} />
    </Option>
    <If when={profile()?.headphones?.pending}>
      <Option title="Restore speakers" note="Playback may still be active.">
        <Control id="restore-speakers" label="Unmute" press={()=>Bip.audio("restore-speakers","",0).catch(e=>message.set(String(e)))} />
      </Option>
    </If>
    <Each of={Object.keys(values()?.hidden ?? {}).filter(k=>values()?.hidden?.[k])}>{id =>
      <Option title={Bip.find(id())?.label || id()} note="Hidden from search">
        <Control id={`restore-${id()}`} label="Restore" press={()=>save("hidden",id(),null)} />
      </Option>}
    </Each>
  </View>;
}

function Files() {
  const path=signal("");
  const roots=()=>values()?.files?.roots ?? [];
  const add=async (root:string)=>{
    if (!root || roots().includes(root)) return;
    await save("files","roots",[...roots(),root]);
    if (roots().includes(root)) path.set("");
  };
  return <View>
    <Option title="Search folders" note={roots().length ? source("files.roots") : "Choose where Bip should look for files."}>
      <If when={!roots().includes("~")}><Control id="home-root" label="Add Home" press={()=>add("~")} /></If>
    </Option>
    <Each of={roots()}>{root=>
      <Option title={root()==="~"?"Home":root()}><Control id={`remove-${root()}`} label="Remove" press={()=>save("files","roots",roots().filter(v=>v!==root()))} /></Option>}
    </Each>
    <View class="flex-row items-center gap-2 py-3">
      <Field label="Folder path, e.g. ~/Projects" id="root" value={path()} set={path.set} submit={()=>add(path().trim())} />
      <Control id="add-root" label="Add" disabled={!path().trim()} press={()=>add(path().trim())} />
    </View>
    <Option title="Return key" note="⌘Return does the other action.">
      <Choices id="enter" options={{reveal:"Show in Finder",open:"Open"}} value={values()?.files?.enter ?? "reveal"} set={v=>save("files","enter",v)}/>
    </Option>
    <Option title="Include hidden files" note={source("files.hidden")}>
      <Toggle id="hidden" label="Include hidden files" checked={!!values()?.files?.hidden} set={v=>save("files","hidden",v)} />
    </Option>
  </View>;
}

function extensionCards(surface: "launcher" | "island") {
  return guests().flatMap(e => e[surface].map(id => ({
    id, title: e[surface].length === 1 ? e.title : `${e.title} · ${id.split("/")[1]}`,
  })));
}

function ExtensionCards(p: { surface: "launcher" | "island" }) {
  const placed = () => p.surface === "island" ? values()?.island?.widgets ?? [] : widgets().flat().map(c => c.split(":")[0]);
  function place(id: string, add: boolean) {
    if (p.surface === "island") return save("island", "widgets", add ? [...placed(), id] : placed().filter(c => c !== id));
    const rows = [...widgets()];
    let i = rows.findIndex(row => add ? row.length < 4 : row.some(c => c.startsWith(`${id}:`)));
    if (i === -1) {
      if (!add) return;
      if (rows.length === 2) return message.set("Remove a widget first. Both rows are full.");
      i = rows.length;
    }
    const cards = (rows[i] ?? []).map(c => c.split(":")[0]).filter(c => c !== id);
    if (add) cards.push(id);
    rows[i] = fitCards(cards);
    return save("launcher", "widgets", rows.filter(row => row.length));
  }
  return <Each of={extensionCards(p.surface)} key={o=>o.id}>{card => (
    <Option title={card().title} note="Extension widget">
      <Toggle id={`card-${card().id}`} label={card().title} checked={placed().includes(card().id)} set={add=>place(card().id, add)} />
    </Option>
  )}</Each>;
}

function Cards() {
  const options:Record<string,string[][]>={
    Both:[["ai-usage/limits:6","now-playing:6"]],
    Stacked:[["ai-usage/limits:12"],["now-playing:12"]],
    Limits:[["ai-usage/limits:12"]], Music:[["now-playing:12"]],
  };
  const labels=Object.fromEntries(Object.keys(options).map(k=>[k,k]));
  const chosen=()=>Object.keys(options).find(k=>JSON.stringify(options[k])===JSON.stringify(widgets())) ?? "";
  const hidden=()=>!!values()?.launcher?.widgets_hidden;
  function title(id: string) {
    if (id === "ai-usage/limits") return "AI limits";
    if (id === "now-playing") return "Now playing";
    return extensionCards("launcher").find(card => card.id === id)?.title ?? id;
  }
  return <View>
    <Option title="Widget layout" note={hidden()?"Hidden. Your layout is saved.":"Cards appear when the search field is empty."}>
      <Toggle id="show-widgets" label="Show widgets in the launcher" checked={!hidden()} set={show=>save("launcher","widgets_hidden",!show)} />
    </Option>
    <View class="py-3"><Choices id="layout" options={labels} value={chosen()} set={v=>save("launcher","widgets",options[v])} /></View>
    <Each of={widgets()}>{row=><View class="flex-row gap-2 pb-2">
      <Each of={row()}>{card=><View style={{flex:Number(card().split(":").at(-1))}} class="h-[64px] rounded-xl bg-keycap items-center justify-center">
        <Text class="text-[13px] text-foreground font-medium line-clamp-1">{title(card().split(":")[0])}</Text>
      </View>}</Each>
    </View>}</Each>
    <Option title="Read AI limits" note="Read Codex and Antigravity (Gemini) through their local tools.">
      <Toggle id="usage" label="Read AI limits" checked={!!values()?.launcher?.usage} set={v=>save("launcher","usage",v)} />
    </Option>
    <If when={widgets()[0]?.length===2}>
      <Option title="Card order"><Control id="swap" label="Swap cards" press={()=>save("launcher","widgets",[[...widgets()[0]].reverse(), ...widgets().slice(1)])}/></Option>
    </If>
    <ExtensionCards surface="launcher" />
  </View>;
}

function Bindings(p:{links:boolean}) {
  const entry=assignment();
  const table=()=>p.links?"quicklinks":"hotkeys";
  const defaults=()=>p.links ? profile()?.sites ?? {} : {};
  const list=():Record<string,string>=>({...defaults(),...values()?.[table()]});
  const shortcut=p.links && entry?.id.startsWith("link:") ? entry.id.slice(5) : "";
  const duplicate=p.links && entry?.id.startsWith("duplicate:") ? entry.id.slice(10) : "";
  const address=entry?.group==="Files" ? `file://${entry.target.split("/").map(encodeURIComponent).join("/")}` : list()[duplicate || shortcut] ?? "";
  const target=signal(p.links?address:entry ? (entry.kind==="Application"?`app:${entry.id}`:entry.id):"bip.toggle");
  const key=signal(shortcut);
  const editing=signal(shortcut);
  const alias=signal(entry ? values()?.aliases?.[entry.id] ?? "" : "");
  const add=async()=>{
    const name=key().trim().toLowerCase();
    if(!name || !target().trim()) return;
    if(list()[name] && name !== editing()) return message.set("That shortcut is already assigned. Edit or remove it first.");
    await save(table(),name,target().trim());
    if(!message()) { key.set(""); editing.set(""); if(p.links) target.set(""); }
  };
  return <View class="gap-2">
    <Option title={p.links?(duplicate?`Duplicate ${duplicate}`:"Site shortcuts"):entry?.label ?? "Global shortcuts"}
      note={p.links?"Use {query} or {argument} for typed text, {date} for today, or {clipboard} for text you approve before opening an HTTPS link.":"Select a row and press ⇧⌘, to assign its shortcut or alias."} />
    <View class="flex-row gap-2">
      <Field id="binding-key" label={p.links?"Shortcut":"ctrl+alt+j"} value={key()} set={key.set}/>
      <Field id="binding-target" label={p.links?"URL template":"Command ID"} value={target()} set={target.set} submit={add}/>
      <Control id="add-binding" label="Save" press={add}/>
    </View>
    <If when={entry && !p.links}>
      <View class="flex-row gap-2">
        <Field id="alias" label="Search alias" value={alias()} set={alias.set}/>
        <Control id="set-alias" label="Set alias" press={()=>save("aliases",entry!.id,alias().trim() || null)} />
      </View>
    </If>
    <Each of={Object.keys(list())}>{name => <Option title={name()} note={list()[name()] || "Disabled"}>
      <If when={p.links}><Control id={`edit-${name()}`} label="Edit" press={()=>{editing.set(name());key.set(name());target.set(list()[name()]);}} /></If>
      <Control id={`remove-${name()}`} label={list()[name()] ? "Remove" : "Restore"}
        press={()=>save(table(),name(),name() in defaults() && list()[name()] ? "" : null)} />
    </Option>}</Each>
    <If when={!p.links}><Option title="⌃⌥Space" note="Reserved for Bip Prototype" /></If>
  </View>;
}

function ClipboardSettings() {
  const status=resource(async()=>await Bip.clipboard("status",0,"","") as {running:boolean;bytes:number;always_allowed:boolean});
  const toggle=async()=>{
    try {
      await Bip.clipboard(status()?.running?"disable":"enable",0,"","");
      await refresh("config");
    } catch(e){message.set(String(e));}
    status.refetch();
  };
  return <View>
    <Option title="Capture clipboard history" note={status()?.running?"Stored locally. Concealed copies are skipped.":"Start capture only after allowing clipboard access."}>
      <Toggle label="Capture clipboard history" id="capture" checked={!!status()?.running} set={toggle}/>
    </Option>
    <Option title="Storage" note="History is unencrypted on this Mac."><Text class="text-[13px] text-foreground">{Math.ceil((status()?.bytes ?? 0)/1024)} KB</Text></Option>
    <Option title="Keep unpinned items" note="Shortening this period deletes older items immediately."/>
    <View class="gap-1 py-3">
      <Each of={[["1d","3d","1w","2w"],["1mo","3mo","1y","forever"]]}>{times=>
        <Choices id="retention" options={Object.fromEntries(times().map(t=>[t,t]))} value={values()?.clipboard?.keep ?? "forever"} set={v=>save("clipboard","keep",v)}/>}
      </Each>
    </View>
  </View>;
}

export function Settings() {
  keymap.bind("mod+w",()=>section.set(""),{when:"always"});
  return <Surface><View class="flex-1 flex-row" desktop={{windowDrag:true}}>
    <View class="w-[175px] px-3 py-4 border-r border-border gap-1">
      <Text class="px-2.5 pb-3 text-[16px] font-semibold text-foreground">Bip Settings</Text>
      <Each of={Object.keys(sections)}>{id=><Control wide id={`settings-${id()}`} label={sections[id()]} selected={section()===id()} press={()=>section.set(id())} />}</Each>
      <View class="flex-1" />
      <Control id="config-folder" label="Open config folder" press={()=>open("settings")} />
    </View>
    <View class="flex-1 px-6 py-4 bg-veil">
      <View class="flex-row items-center justify-between pb-2">
        <Text class="text-[19px] font-semibold text-foreground">{sections[section()]}</Text>
        <Control id="settings-close" label="Done" press={()=>section.set("")} />
      </View>
      <Scroll class="flex-1" keyboardShouldPersistTaps="always" desktop={{windowDrag:false}}>
        <If when={section()==="general"}><General /></If>
        <If when={section()==="files"}><Files /></If>
        <If when={section()==="widgets"}><Cards /></If>
        <If when={section()==="hotkeys"}><Bindings links={false} /></If>
        <If when={section()==="links"}><Bindings links /></If>
        <If when={section()==="clipboard"}><ClipboardSettings /></If>
        <If when={section()==="island"}>
          <Option title="Show Dynamic Island" note="Keep this off while another notch utility is running."><Toggle id="enable-island" label="Show Dynamic Island" checked={!!values()?.island?.enabled} set={v=>save("island","enabled",v)} /></Option>
          <Option title="Open on"><Choices id="island-open" options={{hover:"Hover",click:"Click"}} value={values()?.island?.open_on ?? "hover"} set={v=>save("island","open_on",v)} /></Option>
          <Option title="Trackpad feedback"><Toggle id="haptics" label="Trackpad feedback" checked={values()?.island?.haptics !== false} set={v=>save("island","haptics",v)} /></Option>
          <Option title="Full-screen apps"><Choices id="fullscreen" options={{hide:"Hide",show:"Show"}} value={values()?.island?.full_screen ?? "hide"} set={v=>save("island","full_screen",v)} /></Option>
          <Option title="Volume and brightness keys" note={profile()?.needsAccessibility ? "Needs permission to control the entire Mac." : "Show levels in the island. Requires full Accessibility access."}>
            <If when={profile()?.needsAccessibility}>
              <Control id="media-access" label="Open Settings" press={()=>open("accessibility")} />
            </If>
            <Toggle id="media-keys" label="Volume and brightness keys" checked={!!values()?.island?.media_keys} set={v=>save("island","media_keys",v)} />
          </Option>
          <Option title="Amp threads" note="Read active threads from the local Amp CLI."><Toggle id="agents" label="Amp threads" checked={!!values()?.island?.agents} set={v=>save("island","agents",v)} /></Option>
          <Option title="Agent sounds"><Toggle id="sounds" label="Agent sounds" checked={values()?.sounds?.agents !== false} set={v=>save("sounds","agents",v)} /></Option>
          <ExtensionCards surface="island" />
        </If>
        <If when={section()==="switcher"}>
          <Option title="⌘Tab stays with macOS" note="The signed switcher probe needs a live test with FinderTab closed before Bip can take over this shortcut." />
          <Option title="System access" note="The probe needs Accessibility for the entire Mac. Window previews also need Screen Recording.">
            <Control id="ax" label="Open Settings" press={()=>open("accessibility")} />
          </Option>
        </If>
      </Scroll>
      <If when={message()}><Text class="text-[12px] text-destructive line-clamp-3">{message()}</Text></If>
    </View>
  </View></Surface>;
}

export function SettingsWindow(p:{close:()=>void}) {
  return <Window id="settings" title="Bip Settings" kind="normal" open={!!section()} onOpenChange={e=>{if(!e.open)p.close();}}
    onFocusChange={({focused})=>{if(focused && section()==="island" && values()?.island?.media_keys) void refresh("accessibility");}}
    defaultSize={{width:672,height:418}} defaultPosition="center" restoreBounds closeOnEscape
    transparent shadow resizable={false} maximizable={false} frame="none">
    <Settings />
  </Window>;
}
