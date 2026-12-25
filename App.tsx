import { UrlScheme, cleanup, computed, effect, mount, signal } from "nsh";
import { Application, Tray, Window, displays } from "nsh/desktop";
import { checkForUpdate, downloadUpdate, installAndRestart, type AppUpdate } from "nsh/updater";
import { Bip, Extensions, type ResultRow } from "bip-native";
import { backgroundTasks } from "./src/features/extensions";
import { openLink } from "./src/palette/Links";
import { Palette } from "./src/palette/Palette";
import { ScriptHud, hud } from "./src/palette/Prompt";
import { power, runPower } from "./src/state/power";
import { assignment, fileRevision, message, profile, quit, refresh, section } from "./src/state/profile";
import { SettingsWindow } from "./src/settings/Settings";
import { Cleaning } from "./src/features/cleaning";
import { Island, announce } from "./src/island";
import { size } from "./src/ui/tokens";
import { windowBackdrop } from "./src/ui/glass";

type KernelEvent =
  | { kind: "apps" | "config" | "headphones" | "media-keys" | "power" | "island" | "files" | "audio" | "copied" }
  | { kind: "level"; channel: string; percent: number; muted: boolean }
  | { kind: "reload"; name: string }
  | { kind: "hotkey"; id: string }
  | { kind: "run"; id: string; args: string[] };

function displayUnderPointer() {
  const all = displays();
  if (!all.length) return undefined;
  let pt: { x: number; y: number } | null | undefined;
  try {
    pt = Bip.pointerLocation?.() as { x: number; y: number } | null | undefined;
  } catch {
    pt = null;
  }
  if (pt && Number.isFinite(pt.x) && Number.isFinite(pt.y)) {
    const hit = all.find(d => {
      const { origin, size: bounds } = d.bounds;
      return pt!.x >= origin.x && pt!.x < origin.x + bounds.width &&
        pt!.y >= origin.y && pt!.y < origin.y + bounds.height;
    });
    if (hit) return hit;
  }
  return all.find(d => d.primary) ?? all[0];
}

function position() {
  const area = displayUnderPointer()?.visibleBounds;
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
  const focused = signal(true);
  const cleaning = signal(false);
  const revision = signal(0);
  const reset = signal(0);
  let execute: (row: ResultRow, args: string[], background?: boolean) => void;
  let search: (text: string) => void;
  let currentPage: () => string;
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
  const readyUpdate = signal<AppUpdate | null>(null);
  async function checkMixer() {
    adjusted.set(!!await Bip.audio("adjusted", "", 0));
  }
  async function restartToUpdate() {
    try {
      await Bip.request({ method: "updates.restart", force: true });
      await installAndRestart();
    } catch (e) {
      message.set(String(e));
    }
  }
  const countdown = computed(() => power().active ? power().label : "");
  cleanup(() => Tray.set(null));
  effect(() => {
    const label = countdown();
    const pendingUpdate = readyUpdate();
    if (!label && !adjusted() && !pendingUpdate) return Tray.set(null);
    Tray.set({
      title: label ? [{ text: label }] : undefined,
      tooltip: label ? `Keep Awake · ${label}` : pendingUpdate ? `Bip · Restart to Update (${pendingUpdate.version})` : "Bip · Volume Mixer",
      menu: [
        ...(pendingUpdate ? [{ label: `Restart to Update (${pendingUpdate.version})`, onSelect: () => { void restartToUpdate(); } }] : []),
        { label: "Settings…", onSelect: () => settings() },
        { label: "Quit Bip", onSelect: quit },
      ],
    });
  });
  async function event(ev: KernelEvent) {
    switch (ev.kind) {
      case "copied":
        return announce("Copied", "✓");
      case "level":
        return announce(ev.channel === "volume" ? "Volume" : "Brightness", ev.muted ? "Muted" : `${ev.percent}%`);
      case "power":
        return runPower("status");
      case "island":
        return revision.update(n => n + 1);
      case "files":
        return fileRevision.update(n => n + 1);
      case "audio":
        return checkMixer();
      case "reload":
        if (!(await Extensions.list()).some(e => e.name === ev.name && e.enabled)) return message.set("Extension unavailable");
        Extensions.reload(ev.name);
        return refresh("extensions");
      case "apps":
      case "config":
      case "headphones":
      case "media-keys":
        return refresh(ev.kind);
      case "hotkey":
      case "run": {
        if (cleaning()) return;
        const id = ev.id;
        const args = ev.kind === "run" ? ev.args : [];
        if (id === "bip.toggle") {
          if (section()) return section.set("");
          return visible() ? hide() : show();
        }
        if (id.startsWith("app:")) return Bip.toggleApp(id.slice(4));
        const row = Bip.find(id);
        if (!row) {
          section.set("");
          if (!visible()) show(true);
          return message.set("Command unavailable");
        }
        if (visible() && currentPage() === row.id && row.actions[0] === "view") {
          return hide();
        }
        execute(row, args, true);
      }
    }
  }

  const fail = (e: unknown) => message.set(String(e));
  cleanup(Application.on("reopen", () => section() ? Window.get("settings")?.focus() : show()));
  const stop = Bip.onEvent(value => event(value as KernelEvent).catch(fail));
  cleanup(() => { void stop.then(unsubscribe => unsubscribe()); });
  const stopExt = Extensions.onLauncherEvent(raw => {
    const ev = raw as { kind?: string; message?: string; title?: string; detail?: string };
    if (ev.kind === "toast" && ev.message) message.set(ev.message);
    else if (ev.kind === "hud" && ev.title) announce(ev.title, ev.detail ?? "");
    else if (ev.kind === "close") hide(true);
  });
  cleanup(() => { void stopExt.then(unsubscribe => unsubscribe()); });
  const ready = refresh("start");
  ready.then(checkMixer).catch(fail);
  ready.then(() => runPower("status")).catch(fail);
  ready.then(async () => {
    const mode = profile()?.values.updates?.mode ?? "ask";
    if (mode === "off") return;
    const status = await Bip.request({ method: "updates.status" }) as { checkDue?: boolean; feedUrl?: string };
    if (!status?.checkDue) return;
    const available = await checkForUpdate({ url: status.feedUrl });
    if (!available) return;
    if (available.canInstall) {
      await downloadUpdate();
      readyUpdate.set(available);
      if (mode === "install" && !visible() && !cleaning()) {
        await Bip.request({ method: "updates.restart", palette_visible: visible(), active_script_count: 0 });
        await installAndRestart();
      }
    }
  }).catch(() => {});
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
    <Window id="main" title="Bip" kind={p.interactive ? "popup" : "normal"} frame="none" resizable={false}
      transparent backdrop={windowBackdrop(focused(), !!profile()?.reduceTransparency)}
      defaultSize={size} defaultPosition={position()} closeOnEscape={false}
      closeOnBlur={false} closeOnPress={false} onClosePress={() => hide()}
      onFocusChange={({ focused: next }) => { focused.set(next); if (!next && visible()) hide(); }}>
      <Palette hide={hide} show={() => { section.set(""); if (!visible()) show(true); }}
        reset={reset()} visible={visible()} focused={focused()} settings={settings}
        connect={(run, find, page) => { execute = run; search = find; currentPage = page; }}
        clean={() => { cleaning.set(true); hide(true); }} />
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
