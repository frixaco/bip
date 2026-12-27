import { Text, View, cleanup, computed, effect, keymap, linkedSignal, openUrl, resource, signal, type InputRef, type KeyEvent, type ViewRef } from "nsh";
import { Button, Input } from "nsh/base";
import { Bip } from "bip-native";
import { canonicalChord, hotkeyConflicts } from "../state/hotkeys";
import { assignment, capabilities, message, profile, refresh, save } from "../state/profile";
import { Control, DialogBox, Dropdown, Field, IconButton, Option } from "../ui/Controls";
import { Icon, type IconName } from "../ui/Icons";
import { cardSurface, inputBase } from "../ui/tokens";
import { CommandEditor, resolveCommandIcon, type ScriptCommand } from "./CommandEditor";

const values = () => profile()?.values;

const activeRecorder = signal<symbol | null>(null);
const activeCaptureHandler: { current: ((chord: string) => void) | null } = { current: null };
export const recordingShortcut = computed(() => activeRecorder() !== null);
export function clearRecording() {
  if (activeRecorder() !== null) activeRecorder.set(null);
}
export function deliverCapturedShortcut(chord: string): void {
  activeCaptureHandler.current?.(chord);
}

const MODIFIER_ONLY_KEYS = new Set([
  "shift", "control", "ctrl", "alt", "option", "meta", "super", "command", "cmd",
  "capslock", "fn", "fnlock", "hyper", "numlock", "scrolllock", "symbol", "dead", "unidentified",
]);

const CODE_MAP: Record<string, string> = {
  Space: "space",
  Enter: "enter",
  NumpadEnter: "enter",
  Tab: "tab",
  Backspace: "backspace",
  Delete: "delete",
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
  Comma: ",",
  Period: ".",
  Minus: "-",
  Equal: "=",
  Slash: "/",
  Backslash: "\\",
  BracketLeft: "[",
  BracketRight: "]",
  Semicolon: ";",
  Quote: "'",
  Backquote: "`",
};

const KEY_MAP: Record<string, string> = {
  " ": "space",
  space: "space",
  spacebar: "space",
  enter: "enter",
  return: "enter",
  numpadenter: "enter",
  tab: "tab",
  backspace: "backspace",
  delete: "delete",
  up: "up",
  down: "down",
  left: "left",
  right: "right",
  arrowup: "up",
  arrowdown: "down",
  arrowleft: "left",
  arrowright: "right",
  comma: ",",
  period: ".",
  minus: "-",
  plus: "=",
  equal: "=",
  slash: "/",
  backslash: "\\",
  bracketleft: "[",
  bracketright: "]",
  semicolon: ";",
  quote: "'",
  backquote: "`",
};

const DISPLAY_KEYS_MAC: Record<string, string> = {
  cmd: "⌘",
  command: "⌘",
  meta: "⌘",
  super: "⌘",
  ctrl: "⌃",
  control: "⌃",
  alt: "⌥",
  opt: "⌥",
  option: "⌥",
  shift: "⇧",
  space: "Space",
  enter: "↵",
  return: "↵",
  tab: "⇥",
  esc: "Esc",
  escape: "Esc",
  up: "↑",
  down: "↓",
  left: "←",
  right: "→",
  backspace: "⌫",
  delete: "⌦",
};

const DISPLAY_KEYS_WIN: Record<string, string> = {
  ...DISPLAY_KEYS_MAC,
  cmd: "Win",
  command: "Win",
  meta: "Win",
  super: "Win",
  win: "Win",
  ctrl: "Ctrl",
  control: "Ctrl",
  alt: "Alt",
  opt: "Alt",
  option: "Alt",
  shift: "Shift",
  enter: "Enter",
  return: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Del",
};

const COMMAND_PRESETS = [
  { value: "bip.toggle", label: "Toggle Bip Launcher (bip.toggle)" },
  { value: "clipboard.history", label: "Clipboard History (clipboard.history)" },
  { value: "files.search", label: "Search Files (files.search)" },
  { value: "mixer", label: "Volume Mixer (mixer)" },
  { value: "keep-awake.toggle", label: "Toggle Keep Awake (keep-awake.toggle)" },
  { value: "cleaning.start", label: "Start Cleaning Mode (cleaning.start)" },
];

export function normalizeChord(raw: string): string {
  return canonicalChord(raw);
}

export function formatChordParts(raw: string): string[] {
  const normalized = normalizeChord(raw);
  if (!normalized) return [];
  const table = capabilities().modifierStyle === "mac" ? DISPLAY_KEYS_MAC : DISPLAY_KEYS_WIN;
  return normalized.split("+").map(part => table[part] ?? part.toUpperCase());
}

export function keyEventToChord(e: KeyEvent): { chord?: string; cancelled?: boolean; cleared?: boolean; error?: string } {
  const rawKey = (e.key || "").trim();
  const lowerKey = rawKey.toLowerCase();
  const code = e.code || "";
  const mods: string[] = [];
  if (e.modifiers.control) mods.push("ctrl");
  if (e.modifiers.alt) mods.push("alt");
  if (e.modifiers.shift) mods.push("shift");
  if (e.modifiers.platform) mods.push("cmd");

  if ((lowerKey === "escape" || code === "Escape") && mods.length === 0) {
    return { cancelled: true };
  }
  if ((lowerKey === "backspace" || lowerKey === "delete" || code === "Backspace" || code === "Delete") && mods.length === 0) {
    return { cleared: true };
  }
  if (MODIFIER_ONLY_KEYS.has(lowerKey) || /^(Shift|Control|Alt|Meta)(Left|Right)$/.test(code)) {
    return {};
  }

  let key = "";
  if (code in CODE_MAP) key = CODE_MAP[code];
  else if (/^Key[A-Z]$/.test(code)) key = code.slice(3).toLowerCase();
  else if (/^Digit[0-9]$/.test(code)) key = code.slice(5);
  else if (/^F([1-9]|1[0-9]|20)$/.test(code)) key = code.toLowerCase();
  else if (lowerKey in KEY_MAP) key = KEY_MAP[lowerKey];
  else if (/^f([1-9]|1[0-9]|20)$/.test(lowerKey)) key = lowerKey;
  else if (e.key === " ") key = "space";
  else if (lowerKey.length === 1 && !/\s/.test(lowerKey)) key = lowerKey;

  if (!key) return { error: "Unsupported key. Try a letter, number, Space, or function key." };
  const isFunctionKey = /^f([1-9]|1[0-9]|20)$/.test(key);
  const hasPrimaryModifier = mods.some(m => m === "cmd" || m === "alt" || m === "ctrl");
  if (!hasPrimaryModifier && !isFunctionKey) {
    const modHint = capabilities().modifierStyle === "mac" ? "⌘, ⌥, or ⌃" : "Ctrl, Alt, or Win";
    return { error: `Include a modifier key (${modHint}) or use a function key.` };
  }
  const chord = [...mods, key].join("+");
  if (capabilities().supportsSwitcher && (chord === "cmd+tab" || chord === "shift+cmd+tab")) {
    return { error: "⌘Tab is reserved for the App Switcher." };
  }
  return { chord };
}

export function Keycaps(p: { chord: string; id?: string }) {
  const parts = () => formatChordParts(p.chord);
  return (
    <View testID={p.id} class="flex-row items-center gap-1">
      <Each of={parts()}>
        {cap => (
          <View class="min-w-6 h-6 px-1.5 rounded-[6px] bg-keycap border border-border items-center justify-center">
            <Text class="text-[11px] font-medium text-foreground">{cap()}</Text>
          </View>
        )}
      </Each>
    </View>
  );
}

const PLATFORM_RESERVED_KEYSTROKES = new Set([
  "mod+q", "mod+h", "mod+m", "mod+tab", "shift+mod+tab",
  "alt+mod+h", "ctrl+mod+f", "ctrl+q", "alt+f4", "f11",
]);
const RECORDABLE_KEYS = [
  "space", "enter", "tab", "backspace", "delete", "up", "down", "left", "right",
  "minus", "plus", "=", ",", ".", "/", "[", "]", ";", "'", "`", "\\",
  ..."abcdefghijklmnopqrstuvwxyz0123456789".split(""),
  "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10",
  "f11", "f12", "f13", "f14", "f15", "f16", "f17", "f18", "f19", "f20",
];
const RECORDABLE_MODS = [
  "mod", "alt", "ctrl",
  "shift+mod", "alt+mod", "ctrl+mod",
  "ctrl+alt", "shift+alt", "ctrl+shift",
  "ctrl+alt+mod", "ctrl+shift+mod", "alt+shift+mod",
  "ctrl+alt+shift", "ctrl+alt+shift+mod",
];

function buildRecordableKeystrokes(): string[] {
  const strokes: string[] = [];
  for (const mod of RECORDABLE_MODS) {
    for (const k of RECORDABLE_KEYS) {
      const stroke = `${mod}+${k}`;
      if (!PLATFORM_RESERVED_KEYSTROKES.has(stroke)) strokes.push(stroke);
    }
  }
  for (let i = 1; i <= 20; i++) {
    const stroke = `f${i}`;
    if (!PLATFORM_RESERVED_KEYSTROKES.has(stroke)) strokes.push(stroke);
  }
  return strokes;
}

const RECORDABLE_KEYSTROKES = buildRecordableKeystrokes();

export function ChordRecorder(p: {
  id?: string;
  value: string;
  onRecord: (chord: string) => void;
  onClear?: () => void;
  idleLabel?: string;
  compact?: boolean;
}) {
  const token = Symbol(p.id ?? "chord-recorder");
  const active = () => activeRecorder() === token;
  const hint = signal("");
  let captureRef: ViewRef | undefined;
  let captureFocused = false;
  let focusTimer: ReturnType<typeof setTimeout> | undefined;

  function focusCapture(ref: ViewRef | undefined) {
    captureRef = ref;
    captureFocused = false;
    if (ref && active()) {
      ref.focus();
      queueMicrotask(() => { if (active()) captureRef?.focus(); });
      clearTimeout(focusTimer);
      focusTimer = setTimeout(() => { if (active()) captureRef?.focus(); }, 25);
    }
  }

  function finishChord(raw: string) {
    const normalized = normalizeChord(raw);
    if (!normalized) return;
    if (capabilities().supportsSwitcher && (normalized === "cmd+tab" || normalized === "shift+cmd+tab")) {
      hint.set("⌘Tab is reserved for the App Switcher.");
      return;
    }
    hint.set("");
    setRecording(false);
    p.onRecord(normalized);
  }

  effect(() => {
    if (!active()) return;
    captureRef?.focus();
    const handleNativeCapture = (raw: string) => {
      if (!active()) return;
      if (raw === "__cancel__") {
        stop();
        return;
      }
      if (raw === "__clear__") {
        stop();
        p.onClear?.();
        return;
      }
      if (raw === "__error__") {
        const modHint = capabilities().modifierStyle === "mac" ? "⌘, ⌥, or ⌃" : "Ctrl, Alt, or Win";
        hint.set(`Include a modifier key (${modHint}) or use a function key.`);
        return;
      }
      finishChord(raw);
    };
    activeCaptureHandler.current = handleNativeCapture;
    const captureApi = (Bip as unknown as { hotkeyCapture?: (active: boolean) => void }).hotkeyCapture;
    try {
      captureApi?.(true);
    } catch {
      // Ignore if backend has no native capture hook.
    }
    const unbinds: Array<() => void> = [];
    const bindOne = (stroke: string, handler: (e: { keystroke: string }) => void) => {
      try {
        unbinds.push(keymap.bind(stroke, handler, { when: "always", overFocused: true }));
      } catch {
        // Platform-reserved shortcuts cannot be bound via keymap; onKeyDown still handles hardware events.
      }
    };
    bindOne("escape", () => stop());
    bindOne("backspace", () => { stop(); p.onClear?.(); });
    bindOne("delete", () => { stop(); p.onClear?.(); });
    for (const stroke of RECORDABLE_KEYSTROKES) {
      bindOne(stroke, ({ keystroke }) => finishChord(keystroke));
    }
    cleanup(() => {
      if (activeCaptureHandler.current === handleNativeCapture) {
        activeCaptureHandler.current = null;
      }
      try {
        captureApi?.(false);
      } catch {
        // Ignore cleanup failure.
      }
      for (const unbind of unbinds) unbind();
    });
  });

  cleanup(() => {
    clearTimeout(focusTimer);
    if (activeRecorder() === token) {
      queueMicrotask(() => {
        if (activeRecorder() === token) activeRecorder.set(null);
      });
    }
  });

  function setRecording(next: boolean) {
    if (next) {
      activeRecorder.set(token);
    } else if (activeRecorder() === token) {
      activeRecorder.set(null);
    }
  }

  function start() {
    hint.set("");
    setRecording(true);
    captureRef?.focus();
  }

  function stop() {
    setRecording(false);
    hint.set("");
  }

  function onKeyDown(e: KeyEvent) {
    if (!active() || e.repeat) return;
    const result = keyEventToChord(e);
    if (result.cancelled) {
      stop();
      return;
    }
    if (result.cleared) {
      stop();
      p.onClear?.();
      return;
    }
    if (result.error) {
      hint.set(result.error);
      return;
    }
    if (result.chord) {
      hint.set("");
      setRecording(false);
      p.onRecord(result.chord);
    }
  }

  const baseId = () => p.id ?? "shortcut-recorder";
  const chordParts = () => formatChordParts(p.value);
  const chordLabel = () => chordParts().join(" ");
  return (
    <View class="gap-1.5">
      <View class="flex-row items-center gap-1.5">
        <If
          when={active()}
          else={
            <Button
              testID={baseId()}
              accessibilityLabel={p.value.trim() ? `${p.idleLabel ?? "Change Shortcut"} (${chordLabel()})` : (p.idleLabel ?? "Record Shortcut")}
              onPress={start}
              class={`h-7 px-2.5 rounded-[7px] border border-border bg-secondary hover:bg-accent focus-visible:bg-accent flex-row items-center justify-center gap-1.5 ${
                p.compact ? "min-w-[84px]" : ""
              }`}
            >
              <If
                when={p.value.trim()}
                else={
                  <Text class={`text-[12px] ${p.compact ? "text-muted-foreground" : "font-medium text-foreground"}`}>
                    {p.idleLabel ?? "Record Shortcut"}
                  </Text>
                }
              >
                <Text class="text-[12px] font-medium tabular-nums text-foreground">{chordLabel()}</Text>
              </If>
            </Button>
          }
        >
          <View
            testID={`${baseId()}-capture`}
            accessibilityLabel="Recording shortcut. Press a key combination or Escape to cancel."
            ref={focusCapture}
            focusable
            captureKeys="all"
            onPress={() => captureRef?.focus()}
            onKeyDown={onKeyDown}
            onFocus={() => { captureFocused = true; }}
            onBlur={() => { if (captureFocused) setRecording(false); }}
            class={`h-7 px-2.5 rounded-[7px] border border-primary-border bg-primary-soft flex-row items-center justify-center gap-1.5 ${
              p.compact ? "min-w-[84px]" : ""
            }`}
          >
            <Text class="text-[11.5px] font-medium text-primary">
              {p.compact ? "Press keys…" : "Press keys… (Esc)"}
            </Text>
          </View>
        </If>
        <If when={active() && !p.compact}>
          <Button
            testID={`${baseId()}-cancel`}
            accessibilityLabel="Cancel"
            onPress={stop}
            class="h-7 px-2 rounded-[7px] hover:bg-secondary focus-visible:bg-accent items-center justify-center"
          >
            <Text class="text-[12px] text-muted-foreground">Cancel</Text>
          </Button>
        </If>
        <If when={!active() && p.value.trim() && p.onClear && !p.compact}>
          <Button
            testID={`${baseId()}-clear`}
            accessibilityLabel="Clear"
            onPress={() => p.onClear?.()}
            class="size-7 rounded-[7px] hover:bg-secondary focus-visible:bg-accent items-center justify-center"
          >
            <Icon name="x" size={13} tone="muted" />
          </Button>
        </If>
      </View>
      <If when={hint()}>
        <Text testID={`${baseId()}-hint`} class="text-[11px] text-destructive">{hint()}</Text>
      </If>
    </View>
  );
}

export async function openKeyboardSettings() {
  try {
    const direct = await Promise.resolve(Bip.find("com.apple.Keyboard-Settings.extension"));
    const pane = direct?.id
      ? direct
      : (await Promise.resolve(Bip.search("Keyboard")))?.find(
          row =>
            row.kind === "System Settings"
            && (row.target.toLowerCase().includes("keyboard") || row.label.toLowerCase().includes("keyboard")),
        );
    if (pane?.id) {
      await Bip.perform(pane.id, "", "open", false, false, []);
      return;
    }
  } catch {
    // Fall through to system URL fallback below.
  }
  try {
    await Bip.provider("keyboard");
  } catch {
    try {
      await openUrl("x-apple.systempreferences:com.apple.Keyboard-Settings.extension");
    } catch {
      message.set(`Open ${capabilities().settingsAppName} → Keyboard to adjust system shortcuts.`);
    }
  }
}

export function ToggleOnboarding() {
  const hasToggle = () => Object.values(values()?.hotkeys ?? {}).includes("bip.toggle");
  const saving = signal(false);
  const macStyle = () => capabilities().modifierStyle === "mac";
  const suggestedChord = () => (macStyle() ? "cmd+space" : "alt+space");
  const suggestedLabel = () => (macStyle() ? "Use ⌘Space" : "Use Alt+Space");

  async function bindToggle(chord: string) {
    if (saving() || !chord) return;
    saving.set(true);
    await save("hotkeys", chord, "bip.toggle");
    saving.set(false);
  }

  return (
    <If when={!hasToggle()}>
      <View testID="toggle-onboarding" class={`${cardSurface} p-4 gap-3 border-primary-border bg-primary-soft`}>
        <View class="flex-row items-start gap-3">
          <View class="size-8 rounded-[8px] bg-popover border border-primary-border items-center justify-center">
            <Icon name="keyboard" size={16} tone="primary" />
          </View>
          <View class="flex-1 gap-0.5">
            <Text class="text-[13px] font-medium text-foreground">Set your global shortcut to open Bip</Text>
            <Text class="text-[12px] text-secondary-foreground">
              {macStyle()
                ? "Bip ships with no global shortcut by default. Use ⌘Space or record any custom chord. To use ⌘Space, disable Spotlight’s shortcut in Keyboard Shortcuts."
                : "Bip ships with no global shortcut by default. Use Alt+Space or record any custom chord."}
            </Text>
          </View>
        </View>
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            testID="onboarding-use-cmd-space"
            accessibilityLabel={suggestedLabel()}
            disabled={saving()}
            onPress={() => void bindToggle(suggestedChord())}
            class="h-8 px-3 rounded-[8px] border border-primary-border bg-popover hover:bg-accent focus-visible:bg-accent flex-row items-center gap-2 disabled:opacity-50"
          >
            <Text class="text-[12px] font-medium text-foreground">{suggestedLabel()}</Text>
          </Button>
          <ChordRecorder
            id="onboarding-record"
            value=""
            idleLabel="Record Custom…"
            onRecord={chord => void bindToggle(chord)}
          />
          <If when={macStyle()}>
            <Button
              testID="onboarding-keyboard-settings"
              accessibilityLabel="Open Keyboard Shortcuts"
              onPress={() => void openKeyboardSettings()}
              class="h-8 px-3 rounded-[8px] border border-border bg-secondary hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1.5"
            >
              <Icon name="external-link" size={12} tone="secondary" />
              <Text class="text-[12px] text-foreground">Keyboard Shortcuts…</Text>
            </Button>
          </If>
        </View>
      </View>
    </If>
  );
}

type BindableTarget = {
  id: string;
  label: string;
  kind: string;
  icon?: string | null;
};

type UnifiedRow = {
  key: string;
  targetId: string;
  title: string;
  subtitle: string;
  icon: IconName;
  accent: boolean;
  chord: string;
  alias: string;
  script?: ScriptCommand;
};

export const commandEditorTarget = signal<ScriptCommand | "new" | null>(null);
export const shortcutPickerOpen = signal(false);

export function resetHotkeysView() {
  commandEditorTarget.set(null);
  shortcutPickerOpen.set(false);
}

export function HotkeysHeaderActions() {
  return (
    <If when={commandEditorTarget() === null}>
      <View class="flex-row items-center gap-1.5">
        <Control
          id="hotkeys-new-shortcut"
          label="+ Shortcut"
          selected={shortcutPickerOpen()}
          press={() => shortcutPickerOpen.update(v => !v)}
        />
        <Button
          testID="hotkeys-new-command"
          accessibilityLabel="New Command"
          onPress={() => {
            clearRecording();
            shortcutPickerOpen.set(false);
            commandEditorTarget.set("new");
          }}
          class="h-7 px-2.5 rounded-[8px] bg-primary-soft border border-primary-border hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1"
        >
          <Icon name="plus" size={11} tone="primary" />
          <Text class="text-[12px] font-medium text-primary">Command</Text>
        </Button>
      </View>
    </If>
  );
}

function friendlyTargetMeta(
  targetId: string,
  targets: readonly BindableTarget[],
  scripts: readonly ScriptCommand[],
): { title: string; subtitle: string; icon: IconName; accent: boolean } {
  const script = scripts.find(s => s.id === targetId);
  if (script) {
    return {
      title: script.title,
      subtitle: "Shell command",
      icon: resolveCommandIcon(script.icon),
      accent: false,
    };
  }
  const found = targets.find(t => t.id === targetId);
  if (found) {
    return {
      title: found.label,
      subtitle: found.kind === "Application" ? "App" : found.kind,
      icon: found.kind === "Application"
        ? "grid"
        : found.id === "bip.toggle"
          ? "search"
          : found.kind === "Extension"
            ? "puzzle"
            : "sliders",
      accent: found.id === "bip.toggle",
    };
  }
  const preset = COMMAND_PRESETS.find(c => c.value === targetId);
  if (preset) {
    return {
      title: preset.label.replace(/\s*\([^)]+\)\s*$/, ""),
      subtitle: "Command",
      icon: targetId === "bip.toggle" ? "search" : "sliders",
      accent: targetId === "bip.toggle",
    };
  }
  if (targetId.startsWith("app:")) {
    const bundle = targetId.slice(4);
    const catalogRow = Bip.find(bundle);
    return {
      title: catalogRow?.label || bundle.split(".").at(-1) || bundle,
      subtitle: "App",
      icon: "grid",
      accent: false,
    };
  }
  const catalogRow = Bip.find(targetId);
  return {
    title: catalogRow?.label || targetId,
    subtitle: catalogRow?.kind || "Command",
    icon: targetId.startsWith("cmd:") ? "terminal" : "sliders",
    accent: false,
  };
}

function InlineAliasInput(p: { targetId: string; value: string; disabled?: boolean }) {
  const draft = linkedSignal(() => p.value);
  function commit() {
    const next = draft().trim();
    if (next === p.value.trim()) return;
    void save("aliases", p.targetId, next || null);
  }
  return (
    <Input
      testID={`alias-inline-${p.targetId}`}
      accessibilityLabel={`Alias for ${p.targetId}`}
      placeholder="Add Alias"
      value={draft()}
      disabled={p.disabled}
      onChange={e => draft.set(e.value)}
      onSubmit={commit}
      onBlur={commit}
      class={`w-[104px] ${inputBase}`}
    />
  );
}

function HotkeysPane() {
  const entry = assignment();
  const initialTarget = entry ? (entry.kind === "Application" ? `app:${entry.id}` : entry.id) : "";
  const refreshTick = signal(0);

  const scriptsRes = resource(
    () => [profile(), refreshTick()] as const,
    async () => {
      try {
        const res = await Bip.request({ method: "commands.list" });
        return Array.isArray(res) ? (res as ScriptCommand[]) : [];
      } catch {
        return [];
      }
    },
  );

  const targetsRes = resource(
    () => [profile(), refreshTick()] as const,
    async () => {
      try {
        const res = await Bip.request({ method: "commands.targets" });
        return Array.isArray(res) ? (res as BindableTarget[]) : [];
      } catch {
        return [];
      }
    },
  );

  const scripts = () => scriptsRes() ?? [];
  const targets = () => targetsRes() ?? [];

  const pickerTarget = signal(initialTarget || "bip.toggle");
  const pickerChord = signal("");
  const pickerError = signal("");
  const saving = signal(false);
  const deletingScript = signal<ScriptCommand | null>(null);

  if (entry) {
    shortcutPickerOpen.set(true);
  }

  const hotkeysMap = computed(() => values()?.hotkeys ?? {});
  const aliasesMap = computed(() => values()?.aliases ?? {});
  const conflicts = () => hotkeyConflicts(profile());

  const pickerOptions = computed(() => {
    const list = targets();
    if (list.length > 0) {
      return list.map(t => ({
        value: t.id,
        label: t.label,
        group: t.kind === "Application" ? "Apps" : t.kind === "Script" ? "Custom Commands" : "Commands",
      }));
    }
    return COMMAND_PRESETS.map(p => ({
      value: p.value,
      label: p.label.replace(/\s*\([^)]+\)\s*$/, ""),
      group: "Commands",
    }));
  });

  const rows = computed<UnifiedRow[]>(() => {
    const out: UnifiedRow[] = [];
    const seenTargets = new Set<string>();
    const hotkeys = hotkeysMap();
    const aliases = aliasesMap();
    const scriptList = scripts();
    const targetList = targets();

    const chordForTarget = (targetId: string) =>
      Object.entries(hotkeys).find(([, v]) => v === targetId)?.[0] ?? "";

    // 1. Custom shell commands first (always visible even before assigning a hotkey).
    for (const sc of scriptList) {
      seenTargets.add(sc.id);
      out.push({
        key: `script:${sc.slug}`,
        targetId: sc.id,
        title: sc.title,
        subtitle: "Shell command",
        icon: resolveCommandIcon(sc.icon),
        accent: false,
        chord: chordForTarget(sc.id),
        alias: aliases[sc.id] ?? "",
        script: sc,
      });
    }

    // 2. Every other bound global shortcut (apps, built-in commands, extensions).
    for (const [chord, targetId] of Object.entries(hotkeys)) {
      if (!targetId || seenTargets.has(targetId)) continue;
      seenTargets.add(targetId);
      const meta = friendlyTargetMeta(targetId, targetList, scriptList);
      out.push({
        key: `hotkey:${chord}:${targetId}`,
        targetId,
        title: meta.title,
        subtitle: meta.subtitle,
        icon: meta.icon,
        accent: meta.accent,
        chord,
        alias: aliases[targetId] ?? "",
      });
    }

    return out;
  });

  function isChordTaken(candidate: string, ignoreTarget?: string) {
    const norm = normalizeChord(candidate);
    if (!norm) return false;
    return Object.entries(hotkeysMap()).some(([k, v]) => {
      if (!v) return false;
      if (ignoreTarget && v === ignoreTarget) return false;
      return normalizeChord(k) === norm;
    });
  }

  async function rebindRow(row: UnifiedRow, nextChord: string) {
    const norm = normalizeChord(nextChord);
    if (!norm) return;
    if (isChordTaken(norm, row.targetId)) {
      message.set(`Shortcut ${formatChordParts(norm).join(" ")} is already assigned.`);
      return;
    }
    saving.set(true);
    try {
      const prevKey = Object.entries(hotkeysMap()).find(([, v]) => v === row.targetId)?.[0];
      if (prevKey && normalizeChord(prevKey) !== norm) {
        await save("hotkeys", prevKey, null);
      }
      await save("hotkeys", norm, row.targetId);
    } finally {
      saving.set(false);
    }
  }

  async function clearRowChord(row: UnifiedRow) {
    if (!row.chord) return;
    saving.set(true);
    try {
      await save("hotkeys", row.chord, null);
    } finally {
      saving.set(false);
    }
  }

  async function addQuickShortcut() {
    if (saving()) return;
    const norm = normalizeChord(pickerChord());
    const targetId = pickerTarget().trim();
    if (!targetId) {
      pickerError.set("Pick a command or app.");
      return;
    }
    if (!norm) {
      pickerError.set("Record a shortcut first.");
      return;
    }
    if (isChordTaken(norm)) {
      pickerError.set("That shortcut is already assigned.");
      return;
    }
    saving.set(true);
    pickerError.set("");
    try {
      await save("hotkeys", norm, targetId);
      pickerChord.set("");
      shortcutPickerOpen.set(false);
      assignment.set(undefined);
    } finally {
      saving.set(false);
    }
  }

  async function confirmDeleteScript() {
    const sc = deletingScript();
    if (!sc || saving()) return;
    saving.set(true);
    try {
      await Bip.request({ method: "commands.delete", slug: sc.slug });
      deletingScript.set(null);
      await refresh("config");
      refreshTick.update(n => n + 1);
    } catch (e) {
      message.set(String(e).replace(/^(Error: )+/, ""));
      deletingScript.set(null);
    } finally {
      saving.set(false);
    }
  }

  const editingTarget = () => commandEditorTarget();

  return (
    <View testID="hotkeys-pane" class="gap-3.5">
      <If
        when={editingTarget() !== null}
        else={
          <>
            <ToggleOnboarding />

            <If when={conflicts().length > 0}>
              <View testID="hotkey-conflicts" class={`${cardSurface} p-3.5 gap-1.5 border-destructive`}>
                <View class="flex-row items-center gap-2">
                  <Icon name="alert" size={14} tone="destructive" />
                  <Text class="text-[12px] font-medium text-destructive">Shortcut registration conflict</Text>
                </View>
                <Each of={conflicts()}>
                  {item => (
                    <Text class="text-[12px] text-secondary-foreground">
                      {item().chord ? `${item().chord}: ${item().reason}` : item().reason}
                    </Text>
                  )}
                </Each>
              </View>
            </If>

            {/* Quick Add App / Built-in Shortcut Bar */}
            <If when={shortcutPickerOpen()}>
              <View testID="shortcut-picker-bar" class={`${cardSurface} p-3 gap-2.5`}>
                <View class="flex-row items-center gap-2">
                  <View class="flex-1">
                    <Dropdown
                      id="shortcut-target-picker"
                      label="Choose app or command"
                      placeholder="Choose app or command…"
                      searchable
                      options={pickerOptions()}
                      value={pickerTarget() || null}
                      set={val => {
                        pickerTarget.set(val);
                        pickerError.set("");
                      }}
                    />
                  </View>
                  <ChordRecorder
                    id="record-shortcut"
                    value={pickerChord()}
                    idleLabel="Record…"
                    onRecord={chord => {
                      pickerChord.set(chord);
                      pickerError.set("");
                    }}
                    onClear={() => pickerChord.set("")}
                  />
                  <Control
                    id="add-binding"
                    label="Save"
                    disabled={saving()}
                    press={() => void addQuickShortcut()}
                  />
                  <IconButton
                    id="shortcut-picker-close"
                    icon="x"
                    size={13}
                    tone="muted"
                    label="Close shortcut picker"
                    press={() => {
                      clearRecording();
                      shortcutPickerOpen.set(false);
                      pickerError.set("");
                    }}
                  />
                </View>
                <If when={pickerError()}>
                  <Text class="text-[11.5px] text-destructive">{pickerError()}</Text>
                </If>
              </View>
            </If>

            {/* Unified Commands & Global Shortcuts Card */}
            <View testID="hotkeys-list" class={`${cardSurface} overflow-hidden`}>
              <If
                when={rows().length > 0}
                else={
                  <View class="py-8 items-center gap-2">
                    <Icon name="keyboard" size={20} tone="muted" />
                    <Text class="text-[12px] text-muted-foreground">No shortcuts or custom commands yet</Text>
                  </View>
                }
              >
                <Each of={rows()} key={r => r.key}>
                  {(row, idx) => (
                    <View
                      testID={`hotkey-row-${row().targetId}`}
                      class={`min-h-[54px] px-3.5 py-2 flex-row items-center gap-2.5 ${
                        idx() === rows().length - 1 ? "" : "border-b border-divider"
                      }`}
                    >
                      <View
                        class={`size-[30px] rounded-[8px] border items-center justify-center ${
                          row().accent
                            ? "bg-primary-soft border-primary-border"
                            : "bg-secondary border-divider"
                        }`}
                      >
                        <Icon
                          name={row().icon}
                          size={14}
                          tone={row().accent ? "primary" : "secondary"}
                        />
                      </View>

                      <View class="flex-1 min-w-0 gap-0.5">
                        <Text class="text-[13px] font-medium text-foreground line-clamp-1">
                          {row().title}
                        </Text>
                        <Text class="text-[11px] text-muted-foreground line-clamp-1">
                          {row().subtitle}
                        </Text>
                      </View>

                      <If when={row().targetId !== "bip.toggle"}>
                        <InlineAliasInput
                          targetId={row().targetId}
                          value={row().alias}
                          disabled={saving()}
                        />
                      </If>

                      <ChordRecorder
                        id={`row-chord-${row().targetId}`}
                        value={row().chord}
                        idleLabel="Record…"
                        compact
                        onRecord={next => void rebindRow(row(), next)}
                        onClear={() => void clearRowChord(row())}
                      />

                      <If when={row().script}>
                        {sc => (
                          <IconButton
                            id={`edit-command-${sc().slug}`}
                            icon="edit"
                            size={13}
                            tone="muted"
                            label={`Edit ${sc().title}`}
                            press={() => {
                              clearRecording();
                              commandEditorTarget.set(sc());
                            }}
                          />
                        )}
                      </If>

                      <IconButton
                        id={row().script ? `delete-command-${row().script!.slug}` : `remove-${row().chord}`}
                        icon="trash"
                        size={13}
                        tone="muted"
                        label={row().script ? `Delete ${row().title}` : `Remove shortcut for ${row().title}`}
                        disabled={saving()}
                        press={() => {
                          if (row().script) deletingScript.set(row().script!);
                          else void clearRowChord(row());
                        }}
                      />
                    </View>
                  )}
                </Each>
              </If>
            </View>

            <DialogBox
              id="delete-command-dialog"
              open={!!deletingScript()}
              title={`Delete ${deletingScript()?.title ?? "command"}?`}
              description="This removes the command script and any shortcut or alias bound to it."
              destructive
              onClose={() => { if (!saving()) deletingScript.set(null); }}
              actions={
                <>
                  <Control
                    id="delete-command-cancel"
                    label="Cancel"
                    disabled={saving()}
                    press={() => deletingScript.set(null)}
                  />
                  <Button
                    testID="delete-command-confirm"
                    accessibilityLabel={`Confirm delete ${deletingScript()?.title ?? "command"}`}
                    disabled={saving()}
                    onPress={() => void confirmDeleteScript()}
                    class="h-7 px-2.5 rounded-[8px] border border-destructive bg-secondary hover:bg-accent focus-visible:bg-accent items-center justify-center disabled:opacity-50"
                  >
                    <Text class="text-[12px] font-medium text-destructive">Delete</Text>
                  </Button>
                </>
              }
            />
          </>
        }
      >
        <CommandEditor
          initial={editingTarget() === "new" ? null : (editingTarget() as ScriptCommand)}
          initialChord={
            editingTarget() && editingTarget() !== "new"
              ? (Object.entries(hotkeysMap()).find(([, v]) => v === (editingTarget() as ScriptCommand).id)?.[0] ?? "")
              : ""
          }
          initialAlias={
            editingTarget() && editingTarget() !== "new"
              ? (aliasesMap()[(editingTarget() as ScriptCommand).id] ?? "")
              : ""
          }
          onCancel={() => commandEditorTarget.set(null)}
          onSaved={() => {
            commandEditorTarget.set(null);
            refreshTick.update(n => n + 1);
          }}
        />
      </If>
    </View>
  );
}

export function Bindings(p: { links: boolean }) {
  if (!p.links) return <HotkeysPane />;

  const entry = assignment();
  const table = "quicklinks" as const;
  const defaults = (): Record<string, string> => profile()?.sites ?? {};
  const list = computed(() => ({ ...defaults(), ...values()?.[table] }));
  const shortcut = entry?.id.startsWith("link:") ? entry.id.slice(5) : "";
  const duplicate = signal(entry?.id.startsWith("duplicate:") ? entry.id.slice(10) : "");
  const address = entry?.group === "Files" ? `file://${entry.target.split("/").map(encodeURIComponent).join("/")}` : list()[duplicate() || shortcut] ?? "";
  const target = signal(address);
  const key = signal(shortcut);
  const editing = signal(shortcut);
  const saving = signal(false);
  const tried = signal(false);
  let editor: ViewRef | undefined, keyField: InputRef | undefined, targetField: InputRef | undefined;

  const name = () => key().trim().toLowerCase() === editing().toLowerCase() ? editing() : key().trim().toLowerCase();
  const keyError = () => {
    if (!name()) return "Enter a shortcut.";
    if (name() !== editing()) {
      const candidate = name();
      const taken = Object.keys(list()).some(k => list()[k] && k.toLowerCase() === candidate);
      if (taken) return "That shortcut is already assigned. Edit or remove it first.";
    }
    return "";
  };
  const error = () => !tried() ? "" : keyError() || (!target().trim() ? "Enter a URL template." : "");

  function edit(id = "") {
    tried.set(false);
    duplicate.set("");
    editing.set(id);
    key.set(id);
    target.set(id ? list()[id] || defaults()[id] || "" : "");
    if (id) {
      editor?.reveal({ animated: false });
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
    if (profile() !== before && values()?.[table]?.[id] === value && name() === id && target().trim() === value) edit();
  }

  async function remove(id: string) {
    const before = profile();
    saving.set(true);
    await save(table, id, Object.hasOwn(defaults(), id) && list()[id] ? "" : null);
    saving.set(false);
    if (profile() !== before && editing() === id) edit();
  }

  return (
    <View class="gap-3.5" ref={ref => { editor = ref; }}>
      <View class={`${cardSurface} px-4 py-3 gap-3`}>
        <View class="flex-row items-center justify-between gap-2">
          <View class="flex-1 gap-0.5">
            <Text class="text-[13px] font-medium text-foreground">
              {editing() ? `Edit ${editing()}` : duplicate() ? `Duplicate ${duplicate()}` : "Site shortcuts"}
            </Text>
            <Text class="text-[11px] text-muted-foreground">
              Use {"{query}"} or {"{argument}"} for typed text, {"{date}"} for today, or {"{clipboard}"} for approved clipboard text.
            </Text>
          </View>
          <If when={editing() || duplicate()}>
            <Control id="cancel-binding" label="Cancel" press={() => edit()} />
          </If>
        </View>

        <View class="flex-row items-end gap-2">
          <View class="flex-row w-28">
            <Field
              id="binding-key"
              label="Shortcut"
              example="docs"
              value={key()}
              set={key.set}
              inputRef={ref => { keyField = ref; }}
              invalid={tried() && !!keyError()}
              submit={() => targetField?.focus()}
            />
          </View>
          <Field
            id="binding-target"
            label="URL template"
            example="https://example.com/{query}"
            value={target()}
            set={target.set}
            inputRef={ref => { targetField = ref; }}
            invalid={tried() && !target().trim()}
            submit={add}
          />
          <Control
            id="add-binding"
            label={editing() && name() !== editing() ? "Save as new" : "Save"}
            disabled={saving()}
            press={add}
          />
        </View>

        <If when={error()}>
          <Text class="text-destructive text-[12px]">{error()}</Text>
        </If>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <If
          when={Object.keys(list()).length > 0}
          else={
            <View class="py-4 items-center">
              <Text class="text-[12px] text-muted-foreground">No quicklinks yet.</Text>
            </View>
          }
        >
          <Each of={Object.keys(list())}>
            {(id, idx) => (
              <Option title={id()} note={list()[id()] || "Disabled"} last={idx() === Object.keys(list()).length - 1}>
                <Control id={`edit-${id()}`} label="Edit" subject={id()} press={() => edit(id())} />
                <Control
                  id={`remove-${id()}`}
                  label={Object.hasOwn(defaults(), id()) ? list()[id()] ? "Disable" : "Restore" : "Remove"}
                  subject={id()}
                  disabled={saving()}
                  press={() => remove(id())}
                />
              </Option>
            )}
          </Each>
        </If>
      </View>
    </View>
  );
}
