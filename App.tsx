import { UrlScheme, cleanup, computed, effect, host, mount, signal } from "nsh";
import { Application, Tray, Window, displays } from "nsh/desktop";
import { Bip, Extensions, type ResultRow } from "bip-native";
import trayAwakeIcon from "./assets/icon/tray-awake.svg";
import { invalidateClipboardCache } from "./src/features/clipboard";
import { backgroundTasks } from "./src/features/extensions";
import { OnboardingWindow, initOnboarding, onboardingOpen } from "./src/onboarding/Onboarding";
import { openLink } from "./src/palette/Links";
import { Palette } from "./src/palette/Palette";
import { ScriptHud, hud } from "./src/palette/Prompt";
import { power, runPower } from "./src/state/power";
import {
  assignment,
  capabilities,
  cardActions,
  displayForPointer,
  fileRevision,
  message,
  paletteOrigin,
  parseDurationMs,
  profile,
  quit,
  refresh,
  section,
  type ExtensionCardAction,
} from "./src/state/profile";
import {
  checkForUpdates,
  consumeSelfUpdateEvent,
  installReadyUpdate,
  isLoopbackFeedUrl,
  readyUpdate,
} from "./src/state/updates";
import { SettingsWindow } from "./src/settings/Settings";
import { deliverCapturedShortcut } from "./src/settings/Bindings";
import { Cleaning } from "./src/features/cleaning";
import { Island, announce } from "./src/island";
import { size } from "./src/ui/tokens";
import { windowBackdrop } from "./src/ui/glass";

type KernelEvent =
  | { kind: "apps" | "config" | "headphones" | "media-keys" | "power" | "island" | "files" | "audio" | "copied" | "updates" }
  | { kind: "level"; channel: string; percent: number; muted: boolean }
  | { kind: "reload"; name: string }
  | { kind: "hotkey"; id: string }
  | { kind: "hotkey-captured"; chord: string }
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
  let execute: ((row: ResultRow, args: string[], background?: boolean) => void) | undefined;
  let search: ((text: string) => void) | undefined;
  let currentPage: (() => string) | undefined;
  let resetPalette: (() => void) | undefined;
  let onPaletteHide: (() => void) | undefined;
  let activeScriptCount: (() => number) | undefined;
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
    const localFeed = profile()?.values.updates?.feed_url;
    if (isLoopbackFeedUrl(localFeed) && !readyUpdate()) {
      void checkForUpdates({
        quiet: true,
        force: true,
        mode: profile()?.values.updates?.mode ?? "ask",
        url: localFeed,
      });
    }
  }

  function settings(name = "general", row?: ResultRow) {
    assignment.set(row);
    section.set(name);
  }
  const modalOpen = computed(() => !!section() || onboardingOpen());
  let editing = false;
  effect(() => {
    const open = modalOpen();
    if (open === editing) return;
    editing = open;
    queueMicrotask(() => {
      if (disposed || modalOpen() !== open) return;
      if (open) {
        if (visible()) hide();
      } else if (!visible()) {
        show(true);
      }
    });
  });

  const adjusted = signal(false);
  async function checkMixer() {
    const next = !!await Bip.audio("adjusted", "", 0);
    if (!disposed) adjusted.set(next);
  }
  async function restartToUpdate() {
    try {
      await installReadyUpdate({ force: true });
    } catch (e) {
      if (!disposed) message.set(String(e));
    }
  }
  const awakeActive = computed(() => power().active);
  const timedCountdown = computed(() => power().active && power().remaining !== null ? power().label : "");
  cleanup(() => Tray.set(null));
  effect(() => {
    const awake = awakeActive();
    const label = timedCountdown();
    const pendingUpdate = readyUpdate();
    if (!awake && !adjusted() && !pendingUpdate) return Tray.set(null);
    const updateLabel = pendingUpdate
      ? (pendingUpdate.kind === "package"
        ? `Apply Patch (${pendingUpdate.version} · #${pendingUpdate.build})`
        : `Restart to Update (${pendingUpdate.version})`)
      : "";
    Tray.set({
      icon: awake ? trayAwakeIcon : undefined,
      title: label ? [{ text: label }] : undefined,
      tooltip: awake ? `Keep Awake · ${power().label}` : pendingUpdate ? `Bip · ${updateLabel}` : "Bip · Volume Mixer",
      menu: [
        ...(pendingUpdate ? [{ label: updateLabel, onSelect: () => { void restartToUpdate(); } }] : []),
        { label: "Settings…", onSelect: () => settings() },
        { label: "Quit Bip", onSelect: quit },
      ],
    });
  });
  async function event(ev: KernelEvent) {
    if (disposed) return;
    switch (ev.kind) {
      case "copied":
        invalidateClipboardCache();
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
      case "updates": {
        if (consumeSelfUpdateEvent()) return;
        const mode = profile()?.values.updates?.mode ?? "ask";
        await checkForUpdates({ quiet: true, force: true, mode });
        if (!disposed && mode === "install" && readyUpdate()?.canInstall && !visible() && !cleaning()) {
          await installReadyUpdate({
            force: false,
            paletteVisible: visible(),
            activeScriptCount: activeScriptCount?.() ?? 0,
          });
        }
        return;
      }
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
      case "hotkey-captured":
        return deliverCapturedShortcut(ev.chord);
      case "hotkey":
      case "run": {
        if (cleaning()) return;
        const id = ev.id;
        const args = ev.kind === "run" ? ev.args : [];
        if (id === "bip.toggle") {
          if (section()) return section.set("");
          if (onboardingOpen()) return Window.get("onboarding")?.focus();
          return visible() ? hide() : show();
        }
        if (id.startsWith("app:")) return Bip.toggleApp(id.slice(4));
        const row = Bip.find(id);
        if (!row) {
          section.set("");
          if (!visible()) show(true);
          return message.set("Command unavailable");
        }
        if (visible() && currentPage?.() === row.id && row.actions[0] === "view") {
          return hide();
        }
        execute?.(row, args, true);
      }
    }
  }

  const fail = (e: unknown) => { if (!disposed) message.set(String(e)); };
  cleanup(Application.on("reopen", () =>
    section() ? Window.get("settings")?.focus() : onboardingOpen() ? Window.get("onboarding")?.focus() : show(),
  ));
  const stop = Bip.onEvent(value => event(value as KernelEvent).catch(fail));
  cleanup(() => { void Promise.resolve(stop).then(unsubscribe => { if (typeof unsubscribe === "function") unsubscribe(); }).catch(() => {}); });
  let islandWasEnabled = false;
  effect(() => {
    const enabled = !!profile()?.values.island?.enabled;
    if (islandWasEnabled && !enabled) {
      const evict = (Extensions as unknown as {
        evictIslandCache?: (name: string | null) => Promise<void> | void;
      }).evictIslandCache;
      if (typeof evict === "function") {
        void Promise.resolve(evict(null)).catch(() => {});
      }
    }
    islandWasEnabled = enabled;
  });

  const handleLauncherEvent = (raw: unknown) => {
    if (disposed || !raw || typeof raw !== "object") return;
    const ev = raw as {
      kind?: string;
      message?: string;
      title?: string;
      detail?: string;
      widget?: string;
      actions?: ExtensionCardAction[];
    };
    if (ev.kind === "toast" && ev.message) message.set(ev.message);
    else if (ev.kind === "hud" && ev.title) announce(ev.title, ev.detail ?? "");
    else if (ev.kind === "close") hide(true);
    else if (ev.kind === "card-actions" && typeof ev.widget === "string" && ev.widget) {
      const next = Array.isArray(ev.actions) ? ev.actions : [];
      cardActions.update(prev => ({ ...prev, [ev.widget!]: next }));
    }
  };
  const stopExt = Extensions.onLauncherEvent(handleLauncherEvent);
  cleanup(host.on("launcher-event", handleLauncherEvent));
  cleanup(host.on("hotkey-captured", raw => {
    if (!disposed && typeof raw === "string") deliverCapturedShortcut(raw);
  }));
  cleanup(() => { void Promise.resolve(stopExt).then(unsubscribe => { if (typeof unsubscribe === "function") unsubscribe(); }).catch(() => {}); });
  const ready = refresh("start");
  ready.then(checkMixer).catch(fail);
  ready.then(() => runPower("status")).catch(fail);
  ready.then(() => initOnboarding()).catch(fail);
  ready.then(async () => {
    if (disposed) return;
    const mode = profile()?.values.updates?.mode ?? "ask";
    await checkForUpdates({ quiet: true, mode });
    if (disposed) return;
    if (mode === "install" && readyUpdate()?.canInstall && !visible() && !cleaning()) {
      await installReadyUpdate({
        force: false,
        paletteVisible: visible(),
        activeScriptCount: activeScriptCount?.() ?? 0,
      });
    }
  }).catch(() => {});
  cleanup(UrlScheme.on("open", ({ url }) => {
    if (disposed || cleaning()) return;
    ready.then(() => openLink(url)).then(link => {
      if (disposed || !link || cleaning()) return;
      section.set("");
      show(true);
      if (link.kind === "search") search?.(link.text);
      else execute?.(link.row, link.args);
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
        connect={(run, find, page, reset, onHide, activeScripts) => {
          execute = run; search = find; currentPage = page; resetPalette = reset; onPaletteHide = onHide; activeScriptCount = activeScripts;
        }}
        clean={() => { cleaning.set(true); hide(true); }} />
    </Window>
    <SettingsWindow close={() => section.set("")} />
    <OnboardingWindow />
    <If when={hud()}><ScriptHud /></If>
    <If when={capabilities().supportsIsland && profile()?.values.island?.enabled}>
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
