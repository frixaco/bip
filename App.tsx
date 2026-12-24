import { UrlScheme, cleanup, computed, effect, mount, signal } from "nsh";
import { Application, Tray, Window, displays } from "nsh/desktop";
import { Bip, Extensions, type ResultRow } from "bip-native";
import { backgroundTasks } from "./src/features/extensions";
import { openLink } from "./src/palette/Links";
import { Palette } from "./src/palette/Palette";
import { ScriptHud, hud } from "./src/palette/Prompt";
import { power, runPower } from "./src/state/power";
import { assignment, fileRevision, message, profile, quit, refresh, section } from "./src/state/profile";
import { SettingsWindow } from "./src/settings/Settings";
import { Cleaning } from "./src/ui/Cleaning";
import { Island, announce } from "./src/ui/Island";
import { size } from "./src/ui/tokens";

function position() {
  const area = displays()[0]?.visibleBounds;
  if (!area) return "center" as const;
  return {
    x: Math.round(area.origin.x + (area.size.width - size.width) / 2),
    y: Math.round(area.origin.y + area.size.height * 0.18),
  };
}

function App(p: { interactive: boolean }) {
  Application.setQuitMode("explicit");
  cleanup(Application.on("quitRequest", quit));
  backgroundTasks();
  const visible = signal(true);
  const cleaning = signal(false);
  const revision = signal(0);
  const reset = signal(0);
  let execute: (row: ResultRow, args: string[]) => void;
  let search: (text: string) => void;
  let hiddenAt = 0;

  function hide(clean = false) {
    visible.set(false);
    hiddenAt = clean ? 0 : Date.now();
    Window.get("main")?.hide();
  }

  function show(resume = false) {
    const win = Window.get("main");
    const duration = profile()?.values.launcher?.reopen_within ?? "30s";
    const units: Record<string,number> = { ms: 1, s: 1000, m: 60000, h: 3600000, d: 86400000 };
    const ms = parseInt(duration) * units[duration.replace(/^\d+/, "")];
    if (!resume && Date.now() - hiddenAt >= ms) reset.update(n => n + 1);
    const origin = position();
    if (origin !== "center") win?.setBounds({ origin });
    visible.set(true);
    win?.show();
    win?.focus();
  }

  function settings(name = "general", row?: ResultRow) {
    assignment.set(row);
    section.set(name);
  }
  let editing = false;
  effect(() => {
    if (!!section() === editing) return;
    editing = !editing;
    if (editing) hide();
    else show(true);
  });

  const adjusted = signal(false);
  async function checkMixer() {
    adjusted.set(!!await Bip.audio("adjusted", "", 0));
  }
  const countdown = computed(() => power().active ? power().label : "");
  cleanup(() => Tray.set(null));
  effect(() => {
    const label = countdown();
    if (!label && !adjusted()) return Tray.set(null);
    Tray.set({
      title: label ? [{ text: label }] : undefined,
      tooltip: label ? `Keep Awake · ${label}` : "Bip · Volume Mixer",
      menu: [
        { label: "Settings…", onSelect: () => settings() },
        { label: "Quit Bip", onSelect: quit },
      ],
    });
  });
  effect(() => {
    if (!adjusted()) return;
    const timer = setInterval(() => checkMixer().catch(fail), 1000);
    return () => clearInterval(timer);
  });
  async function event(value: string) {
    if (value === "copied" || value.startsWith("level:")) return announce(value);
    if (value === "power") return runPower("status");
    if (value === "island") return revision.update(n => n + 1);
    if (value === "files") return fileRevision.update(n => n + 1);
    if (value === "audio") return checkMixer();
    if (value.startsWith("reload:")) {
      const name = value.slice(7);
      if (!(await Extensions.list()).some(e => e.name === name && e.enabled)) return message.set("Extension unavailable");
      Extensions.reload(name);
      return refresh("extensions");
    }
    if (value === "apps" || value === "config" || value === "headphones" || value === "media-keys") return refresh(value);
    if (cleaning()) return;
    const { id, args } = value.startsWith("run:") ? JSON.parse(value.slice(4)) : { id: value.slice(4), args: [] };
    if (id === "bip.toggle") {
      if (section()) return section.set("");
      return visible() ? hide() : show();
    }
    if (id.startsWith("app:")) return Bip.toggleApp(id.slice(4));
    const row = Bip.find(id);
    section.set("");
    if (!visible()) show();
    if (!row) return message.set("Command unavailable");
    execute(row, args);
  }

  const fail = (e: unknown) => message.set(String(e));
  cleanup(Application.on("reopen", () => section() ? Window.get("settings")?.focus() : show()));
  const stop = Bip.onEvent(value => event(value).catch(fail));
  cleanup(() => { void stop.then(unsubscribe => unsubscribe()); });
  const ready = refresh("start");
  ready.then(checkMixer).catch(fail);
  ready.then(() => runPower("status")).catch(fail);
  cleanup(UrlScheme.on("open", ({ url }) => {
    if (cleaning()) return;
    ready.then(() => openLink(url)).then(link => {
      if (!link || cleaning()) return;
      section.set("");
      show(true);
      if (link.kind === "search") search(link.text);
      else execute(link.row, link.args);
    }).catch(fail);
  }));

  // An NSPanel can take the real keyboard even in a background-only AppKit host.
  return <>
    <Window id="main" title="Bip Prototype" kind={p.interactive ? "popup" : "normal"} frame="none" resizable={false} transparent shadow
      defaultSize={size} defaultPosition={position()} closeOnEscape={false}
      closeOnBlur={false} closeOnPress={false} onClosePress={() => hide()}
      onFocusChange={({ focused }) => { if (!focused && visible()) hide(); }}>
      <Palette hide={hide} reset={reset()} visible={visible()} settings={settings}
        connect={(run, find) => { execute = run; search = find; }} clean={() => { cleaning.set(true); hide(true); }} />
    </Window>
    <SettingsWindow close={() => section.set("")} />
    <If when={hud()}><ScriptHud /></If>
    <If when={profile()?.values.island?.enabled}>
      <Island revision={revision()} openOn={profile()?.values.island?.open_on ?? "hover"} settings={() => settings("island")} />
    </If>
    <If when={cleaning()}>
      <Cleaning close={warning => { cleaning.set(false); show(); if (warning) message.set(warning); }} />
    </If>
  </>;
}

Bip.prepareLaunch().then(interactive => {
  if (Bip.attach()) mount(() => <App interactive={interactive} />);
  else Application.quit();
}).catch(error => {
  console.error("Bip could not start:", error);
  Application.quit();
});
