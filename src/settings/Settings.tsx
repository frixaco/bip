import { Scroll, Text, View, computed, effect, keymap, resource, signal, type InputRef, type ScrollRef, type ViewRef } from "nsh";
import { Window } from "nsh/desktop";
import { Bip } from "bip-native";
import { fitCards } from "../state/cards";
import { assignment, defaultWidgets, guests, message, profile, refresh, save, section, widgets } from "../state/profile";
import { Choices, Control, Field, Option, Toggle } from "../ui/Controls";
import { Surface } from "../ui";
import { KeepAwake } from "./KeepAwake";
import { Accessibility } from "./Accessibility";

const sections: Record<string,string> = {
  general: "General", widgets: "Widgets", files: "File Search", hotkeys: "Hotkeys & Aliases",
  links: "Quicklinks", clipboard: "Clipboard", keep_awake: "Keep Awake", island: "Dynamic Island", switcher: "App Switcher",
};
const source = (key:string) => profile()?.sources[key] ?? "Default";
const values = () => profile()?.values;
const open = (id:string) => Bip.provider(id).catch(e=>message.set(String(e)));

function Switcher() {
  const prefs = () => values()?.switcher;
  const pictures = () => prefs()?.window_pictures !== false;
  const filter = () => prefs()?.hide_apps_without_windows ?? "all";
  const native = () => !pictures() && filter() === "none";
  const note = () => profile()?.switcherError || (!prefs()?.enabled || native() ? "macOS handles ⌘Tab." :
    !pictures() && filter() === "finder" ? "Bip steps in only when Finder has no windows." : "Release ⌘ to switch. Escape cancels.");
  return <View>
    <Option title="Use ⌘Tab" note={note()}>
      <If when={profile()?.switcherError}><Control id="switcher-retry" label="Try Again" press={()=>refresh("accessibility")} /></If>
      <Toggle id="switcher-enabled" label="Use ⌘Tab" checked={!!prefs()?.enabled} set={v=>save("switcher","enabled",v)} />
    </Option>
    <Option title="Window previews" note={!pictures() ? "Show app icons only." : !profile()?.screenAccess ? "Icons and titles until Screen Recording is allowed." : "Click a preview to focus that window."}>
      <If when={pictures() && prefs()?.enabled && !profile()?.screenAccess}>
        <Control id="switcher-recording" label="Allow Previews" press={()=>open("screen-recording")} />
      </If>
      <Toggle id="switcher-pictures" label="Window previews" checked={pictures()} set={v=>save("switcher","window_pictures",v)} />
    </Option>
    <Option title="Hide apps without windows">
      <Choices id="switcher-hide" options={{all:"All",finder:"Finder",none:"None"}} value={filter()} set={v=>save("switcher","hide_apps_without_windows",v)} />
    </Option>
    <Accessibility id="ax" onGrant={async()=>{if(profile()?.switcherError) await refresh("accessibility");}} />
    <Each of={guests()} key={g=>g.name}>{guest=>(
      <Option title={guest().title} note="Allow this extension to read window titles and focus windows.">
        <Toggle id={`windows-${guest().name}`} label={`Window access for ${guest().title}`} checked={!!values()?.window_access?.[guest().name]} set={v=>save("window_access",guest().name,v)} />
      </Option>
    )}</Each>
  </View>;
}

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

// Compare equivalent separators and dot components without rewriting the user's paths.
const folderKey = (path: string) => path.replace(/\/+/g, "/").replace(/\/\.(?=\/|$)/g, "").replace(/\/$/, "");

function Files() {
  const path = signal("");
  const saving = signal(false);
  const roots = () => values()?.files?.roots ?? [];
  const folders = computed(() => new Set(roots().map(folderKey)));
  const duplicate = () => folders().has(folderKey(path().trim()));
  async function update(next: string[]) {
    if (saving()) return;
    saving.set(true);
    await save("files", "roots", next);
    saving.set(false);
  }
  async function add(root: string) {
    if (!root || saving() || folders().has(folderKey(root))) return;
    await update([...roots(), root]);
    if (path().trim() === root && roots().includes(root)) path.set("");
  }
  return <View>
    <Option title="Search folders" note={roots().length ? source("files.roots") : "Choose where Bip should look for files."}>
      <If when={!folders().has("~")}><Control id="home-root" label="Add Home" disabled={saving()} press={()=>add("~")} /></If>
    </Option>
    <Each of={[...new Set(roots())]}>{root=>
      <Option path title={folderKey(root()) === "~" ? "Home" : root()}>
        <Control id={`remove-${root()}`} label="Remove" subject={root()} disabled={saving()} press={()=>update(roots().filter(v=>v!==root()))} />
      </Option>}
    </Each>
    <View class="flex-row items-center gap-2 py-3">
      <Field label="Folder path, e.g. ~/Projects" id="root" value={path()} set={path.set} invalid={duplicate()} submit={()=>add(path().trim())} />
      <Control id="add-root" label="Add" disabled={saving() || !path().trim() || duplicate()} press={()=>add(path().trim())} />
    </View>
    <If when={duplicate()}><Text class="text-[12px] text-muted-foreground">Already in search folders.</Text></If>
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

const widgetId = (card: string) => card.slice(0, card.lastIndexOf(":"));

function WidgetPlacement(p: { surface: "launcher" | "island" }) {
  const placed = () => p.surface === "island" ? values()?.island?.widgets ?? [] : widgets().flat().map(widgetId);
  function place(id: string, add: boolean) {
    if (p.surface === "island") return save("island", "widgets", add ? [...placed(), id] : placed().filter(c => c !== id));
    const rows = [...widgets()];
    let i = rows.findIndex(row => add ? row.length < 4 : row.some(c => widgetId(c) === id));
    if (i === -1) {
      if (!add) return;
      if (rows.length === 2) return message.set("Remove a widget first. Both rows are full.");
      i = rows.length;
    }
    const cards = (rows[i] ?? []).map(widgetId).filter(c => c !== id);
    if (add) cards.push(id);
    rows[i] = fitCards(cards);
    return save("launcher", "widgets", rows.filter(row => row.length));
  }
  return <>
    <If when={p.surface === "launcher"}>
      <Option title="Keep Awake" note="Start or stop a session from the launcher.">
        <Toggle id="card-keep-awake" label="Keep Awake" checked={placed().includes("keep-awake")} set={add=>place("keep-awake", add)} />
      </Option>
    </If>
    <Each of={extensionCards(p.surface)} key={o=>o.id}>{card => (
      <Option title={card().title} note="Extension widget">
        <Toggle id={`card-${card().id}`} label={card().title} checked={placed().includes(card().id)} set={add=>place(card().id, add)} />
      </Option>
    )}</Each>
  </>;
}

function Cards() {
  const options:Record<string,string[][]>={
    Default:defaultWidgets,
    Both:[["ai-usage/limits:6","now-playing:6"]],
    Stacked:[["ai-usage/limits:12"],["now-playing:12"]],
    Limits:[["ai-usage/limits:12"]], Music:[["now-playing:12"]],
  };
  const labels=Object.fromEntries(Object.keys(options).map(k=>[k,k === "Both" ? "Limits + Music" : k]));
  const chosen=()=>Object.keys(options).find(k=>JSON.stringify(options[k])===JSON.stringify(widgets())) ?? "";
  const hidden=()=>!!values()?.launcher?.widgets_hidden;
  function title(id: string) {
    if (id === "ai-usage/limits") return "AI limits";
    if (id === "keep-awake") return "Keep Awake";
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
        <Text class="text-[13px] text-foreground font-medium line-clamp-1">{title(widgetId(card()))}</Text>
      </View>}</Each>
    </View>}</Each>
    <Option title="Read AI limits" note="Read Codex and Antigravity (Gemini) through their local tools.">
      <Toggle id="usage" label="Read AI limits" checked={!!values()?.launcher?.usage} set={v=>save("launcher","usage",v)} />
    </Option>
    <If when={widgets()[0]?.length===2}>
      <Option title="Card order"><Control id="swap" label="Swap cards" press={()=>save("launcher","widgets",[[...widgets()[0]].reverse(), ...widgets().slice(1)])}/></Option>
    </If>
    <WidgetPlacement surface="launcher" />
  </View>;
}

function Bindings(p:{links:boolean}) {
  const entry = assignment();
  const table = p.links ? "quicklinks" : "hotkeys";
  const defaults = (): Record<string,string> => p.links ? profile()?.sites ?? {} : {};
  const list = computed(() => ({...defaults(), ...values()?.[table]}));
  const shortcut = p.links && entry?.id.startsWith("link:") ? entry.id.slice(5) : "";
  const duplicate = signal(p.links && entry?.id.startsWith("duplicate:") ? entry.id.slice(10) : "");
  const address = entry?.group === "Files" ? `file://${entry.target.split("/").map(encodeURIComponent).join("/")}` : list()[duplicate() || shortcut] ?? "";
  const command = entry?.kind === "Application" ? `app:${entry.id}` : entry?.id ?? "bip.toggle";
  const target = signal(p.links ? address : command);
  const key = signal(shortcut);
  const editing = signal(shortcut);
  const alias = signal(entry ? values()?.aliases?.[entry.id] ?? "" : "");
  const setAlias = () => save("aliases", entry!.id, alias().trim() || null);
  const saving = signal(false);
  const tried = signal(false);
  let editor: ViewRef | undefined, keyField: InputRef | undefined, targetField: InputRef | undefined;

  // TOML keys are case-sensitive, even when two hotkey spellings mean the same chord.
  const name = () => key().trim().toLowerCase() === editing().toLowerCase() ? editing() : key().trim().toLowerCase();
  const keyError = () => !name() ? "Enter a shortcut." : name() !== editing() && Object.keys(list()).some(k => k.toLowerCase() === name() && list()[k])
    ? "That shortcut is already assigned. Edit or remove it first." : "";
  const error = () => !tried() ? "" : keyError() || (!target().trim() ? p.links ? "Enter a URL template." : "Enter a command ID." : "");
  function edit(id = "") {
    tried.set(false);
    duplicate.set("");
    editing.set(id);
    key.set(id);
    target.set(id ? list()[id] || defaults()[id] || "" : p.links ? "" : command);
    if (id) {
      editor?.reveal({animated:false});
      targetField?.focus();
    }
  }
  async function add() {
    if (saving()) return;
    tried.set(true);
    if (error()) return (keyError() ? keyField : targetField)?.focus();
    const id = name(), value = target().trim(), before = profile();
    saving.set(true);
    await save(table, id, value);
    saving.set(false);
    // A successful edit can still report a warning about another binding.
    if (profile() !== before && values()?.[table]?.[id] === value && name() === id && target().trim() === value) edit();
  }
  async function remove(id: string) {
    const before = profile();
    saving.set(true);
    await save(table, id, Object.hasOwn(defaults(), id) && list()[id] ? "" : null);
    saving.set(false);
    if (profile() !== before && editing() === id) edit();
  }
  return <View class="gap-2" ref={ref => editor = ref}>
    <Option title={editing() ? `Edit ${editing()}` : duplicate() ? `Duplicate ${duplicate()}` : p.links ? "Site shortcuts" : entry?.label ?? "Global shortcuts"}
      note={p.links ? "Use {query} or {argument} for typed text, {date} for today, or {clipboard} for text you approve before opening an HTTPS link." : "In the launcher, select a result and press ⇧⌘, to assign a hotkey or alias."}>
      <If when={editing() || duplicate()}><Control id="cancel-binding" label="Cancel" press={()=>edit()} /></If>
    </Option>
    <View class="flex-row items-end gap-2">
      <View class={p.links ? "flex-row w-28" : "flex-row w-36"}>
        <Field id="binding-key" label={p.links ? "Shortcut" : "Hotkey"} example={p.links ? "docs" : "ctrl+alt+j"}
          value={key()} set={key.set} inputRef={ref=>keyField=ref} invalid={tried() && !!keyError()} submit={()=>targetField?.focus()} />
      </View>
      <Field id="binding-target" label={p.links ? "URL template" : "Command ID"} example={p.links ? "https://example.com/{query}" : "bip.toggle"}
        value={target()} set={target.set} inputRef={ref=>targetField=ref} invalid={tried() && !target().trim()} submit={add} />
      <Control id="add-binding" label={editing() && name() !== editing() ? "Save as new" : "Save"} disabled={saving()} press={add}/>
    </View>
    <If when={error()}><Text class="text-destructive text-[12px]">{error()}</Text></If>
    <If when={entry && !p.links && !editing()}>
      <View class="flex-row gap-2">
        <Field id="alias" label="Search alias" value={alias()} set={alias.set} submit={setAlias}/>
        <Control id="set-alias" label="Set alias" press={setAlias} />
      </View>
    </If>
    <Each of={Object.keys(list())}>{id => <Option title={id()} note={list()[id()] || "Disabled"}>
      <Control id={`edit-${id()}`} label="Edit" subject={id()} press={()=>edit(id())} />
      <Control id={`remove-${id()}`} label={Object.hasOwn(defaults(), id()) ? list()[id()] ? "Disable" : "Restore" : "Remove"}
        subject={id()} disabled={saving()} press={()=>remove(id())} />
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
  let pane: ScrollRef | undefined;
  effect(() => { if (section()) pane?.scrollTo({y:0, animated:false}); });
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
      <Scroll ref={ref=>pane=ref} class="flex-1 -mr-3" contentClass="pr-3" fadingEdgeLength={12}
        testID="settings-pane" accessibilityLabel={sections[section()]} keyboardShouldPersistTaps="always" desktop={{windowDrag:false}}>
        <If when={section()==="general"}><General /></If>
        <If when={section()==="files"}><Files /></If>
        <If when={section()==="widgets"}><Cards /></If>
        <If when={section()==="hotkeys"}><Bindings links={false} /></If>
        <If when={section()==="links"}><Bindings links /></If>
        <If when={section()==="clipboard"}><ClipboardSettings /></If>
        <If when={section()==="keep_awake"}><KeepAwake /></If>
        <If when={section()==="island"}>
          <Option title="Show Dynamic Island" note="Keep this off while another notch utility is running."><Toggle id="enable-island" label="Show Dynamic Island" checked={!!values()?.island?.enabled} set={v=>save("island","enabled",v)} /></Option>
          <Option title="Open on"><Choices id="island-open" options={{hover:"Hover",click:"Click"}} value={values()?.island?.open_on ?? "hover"} set={v=>save("island","open_on",v)} /></Option>
          <Option title="Trackpad feedback"><Toggle id="haptics" label="Trackpad feedback" checked={values()?.island?.haptics !== false} set={v=>save("island","haptics",v)} /></Option>
          <Option title="Full-screen apps"><Choices id="fullscreen" options={{hide:"Hide",show:"Show"}} value={values()?.island?.full_screen ?? "hide"} set={v=>save("island","full_screen",v)} /></Option>
          <Option title="Volume and brightness keys" note={profile()?.mediaKeyError || (profile()?.needsAccessibility ?
            "Needs permission to control the entire Mac." : !values()?.island?.enabled ? "Turn on Dynamic Island to use these keys." :
            values()?.island?.media_keys ? "Show levels when the island is visible." : "Requires full Accessibility access.")}>
            <If when={profile()?.mediaKeyError}>
              <Control id="media-retry" label="Check Again" press={()=>refresh("accessibility")} />
            </If>
            <Toggle id="media-keys" label="Volume and brightness keys" checked={!!values()?.island?.media_keys} set={v=>save("island","media_keys",v)} />
          </Option>
          <If when={profile()?.needsAccessibility}><Accessibility id="media-access" onGrant={()=>refresh("accessibility")} /></If>
          <Option title="Amp threads" note="Read active threads from the local Amp CLI."><Toggle id="agents" label="Amp threads" checked={!!values()?.island?.agents} set={v=>save("island","agents",v)} /></Option>
          <Option title="Agent sounds"><Toggle id="sounds" label="Agent sounds" checked={values()?.sounds?.agents !== false} set={v=>save("sounds","agents",v)} /></Option>
          <WidgetPlacement surface="island" />
        </If>
        <If when={section()==="switcher"}><Switcher /></If>
      </Scroll>
      <If when={message()}><Text class="text-[12px] text-destructive line-clamp-3">{message()}</Text></If>
    </View>
  </View></Surface>;
}

export function SettingsWindow(p:{close:()=>void}) {
  return <Window id="settings" title="Bip Settings" kind="normal" open={!!section()} onOpenChange={e=>{if(!e.open)p.close();}}
    onFocusChange={({focused})=>{if(focused && (section()==="switcher" || (section()==="island" && values()?.island?.media_keys))) void refresh("accessibility");}}
    defaultSize={{width:672,height:418}} defaultPosition="center" restoreBounds closeOnEscape
    transparent shadow resizable={false} maximizable={false} frame="none">
    <Settings />
  </Window>;
}
