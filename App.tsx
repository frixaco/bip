import { UrlScheme, cleanup, computed, effect, mount, signal } from "nsh";
import { Application, Tray, Window, displays } from "nsh/desktop";
import { checkForUpdate, downloadUpdate, installAndRestart, type AppUpdate } from "nsh/updater";
import { Bip, Extensions, type ResultRow } from "bip-native";
import { backgroundTasks } from "./src/features/extensions";
import { openLink } from "./src/palette/Links";
import { Palette } from "./src/palette/Palette";
import { ScriptHud, hud } from "./src/palette/Prompt";
import { power, runPower } from "./src/state/power";
import {
  assignment,
  displayForPointer,
  fileRevision,
  message,
  paletteOrigin,
  parseDurationMs,
  profile,
  quit,
  refresh,
  section,
} from "./src/state/profile";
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
  return displayForPointer(all, pt);
}

function position() {
  return paletteOrigin(displayUnderPointer()?.visibleBounds, size);
}

function App(p: { interactive: boolean }) {
  Application.setQuitMode("explicit");
  cleanup(Application.on("quitRequest", quit));
  backgroundTasks();
  let disposed = false;
  cleanup(() => { disposed = true; });
  const visible = signal(true);
  const focused = signal(true);
  const cleaning = signal(false);
  const revision = signal(0);
  let execute: (row: ResultRow, args: string[], background?: boolean) => void;
  let search: (text: string) => void;
  let currentPage: () => string;
  let resetPalette: (() => void) | undefined;
  let onPaletteHide: (() => void) | undefined;
  let hiddenAt = 0;

  function hide(clean = false) {
    visible.set(false);
    hiddenAt = clean ? 0 : Date.now();
    onPaletteHide?.();
    Window.get("main")?.hide();
  }

  function show(resume = false) {
    const win = Window.get("main");
    const ms = parseDurationMs(profile()?.values.launcher?.reopen_within, 30_000);
    if (!resume && (hiddenAt === 0 || Date.now() - hiddenAt >= ms)) resetPalette?.();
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
    const open = !!section();
    if (open === editing) return;
    editing = open;
    queueMicrotask(() => {
      if (disposed || !!section() !== open) return;
      if (open) {
        if (visible()) hide();
      } else if (!visible()) {
        show(true);
      }
    });
  });

  const adjusted = signal(false);
  const readyUpdate = signal<AppUpdate | null>(null);
  async function checkMixer() {
    const next = !!await Bip.audio("adjusted", "", 0);
    if (!disposed) adjusted.set(next);
  }
  async function restartToUpdate() {
    try {
      await Bip.request({ method: "updates.restart", force: true });
      await installAndRestart();
    } catch (e) {
      if (!disposed) message.set(String(e));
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
    if (disposed) return;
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
        if (disposed) return;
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

  const fail = (e: unknown) => { if (!disposed) message.set(String(e)); };
  cleanup(Application.on("reopen", () => section() ? Window.get("settings")?.focus() : show()));
  const stop = Bip.onEvent(value => event(value as KernelEvent).catch(fail));
  cleanup(() => { void Promise.resolve(stop).then(unsubscribe => { if (typeof unsubscribe === "function") unsubscribe(); }).catch(() => {}); });
  const stopExt = Extensions.onLauncherEvent(raw => {
    if (disposed || !raw || typeof raw !== "object") return;
    const ev = raw as { kind?: string; message?: string; title?: string; detail?: string };
    if (ev.kind === "toast" && ev.message) message.set(ev.message);
    else if (ev.kind === "hud" && ev.title) announce(ev.title, ev.detail ?? "");
    else if (ev.kind === "close") hide(true);
  });
  cleanup(() => { void Promise.resolve(stopExt).then(unsubscribe => { if (typeof unsubscribe === "function") unsubscribe(); }).catch(() => {}); });
  const ready = refresh("start");
  ready.then(checkMixer).catch(fail);
  ready.then(() => runPower("status")).catch(fail);
  ready.then(async () => {
    if (disposed) return;
    const mode = profile()?.values.updates?.mode ?? "ask";
    if (mode === "off") return;
    const status = await Bip.request({ method: "updates.status" }) as { checkDue?: boolean; feedUrl?: string } | null;
    if (disposed || !status?.checkDue) return;
    const available = await checkForUpdate(status.feedUrl ? { url: status.feedUrl } : undefined);
    if (disposed || !available) return;
    if (available.canInstall) {
      await downloadUpdate();
      if (disposed) return;
      readyUpdate.set(available);
      if (mode === "install" && !visible() && !cleaning()) {
        await Bip.request({ method: "updates.restart", palette_visible: visible(), active_script_count: 0 });
        if (!disposed) await installAndRestart();
      }
    }
  }).catch(() => {});
  cleanup(UrlScheme.on("open", ({ url }) => {
    if (disposed || cleaning()) return;
    ready.then(() => openLink(url)).then(link => {
      if (disposed || !link || cleaning()) return;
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
        visible={visible()} focused={focused()} settings={settings}
        connect={(run, find, page, reset, onHide) => {
          execute = run; search = find; currentPage = page; resetPalette = reset; onPaletteHide = onHide;
        }}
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
