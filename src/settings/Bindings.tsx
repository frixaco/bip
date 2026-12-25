import { Text, View, cleanup, computed, effect, keymap, openUrl, signal, type InputRef, type KeyEvent, type ViewRef } from "nsh";
import { Button } from "nsh/base";
import { Bip } from "bip-native";
import { canonicalChord, hotkeyConflicts } from "../state/hotkeys";
import { assignment, message, profile, save } from "../state/profile";
import { Control, Dropdown, Field, Option } from "../ui/Controls";
import { Icon } from "../ui/Icons";
import { cardSurface } from "../ui/tokens";

const values = () => profile()?.values;

const activeRecorder = signal<symbol | null>(null);
export const recordingShortcut = computed(() => activeRecorder() !== null);
export function clearRecording() {
  if (activeRecorder() !== null) activeRecorder.set(null);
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

const DISPLAY_KEYS: Record<string, string> = {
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
  return normalized.split("+").map(part => DISPLAY_KEYS[part] ?? part.toUpperCase());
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
    return { error: "Include a modifier key (⌘, ⌥, or ⌃) or use a function key." };
  }
  const chord = [...mods, key].join("+");
  if (chord === "cmd+tab" || chord === "shift+cmd+tab") {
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
}) {
  const token = Symbol(p.id ?? "chord-recorder");
  const active = () => activeRecorder() === token;
  const hint = signal("");
  let captureRef: ViewRef | undefined;

  function focusCapture(ref: ViewRef | undefined) {
    captureRef = ref;
    if (ref && active()) {
      ref.focus();
      queueMicrotask(() => { if (active()) captureRef?.focus(); });
    }
  }

  function finishChord(raw: string) {
    const normalized = normalizeChord(raw);
    if (!normalized) return;
    if (normalized === "cmd+tab" || normalized === "shift+cmd+tab") {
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
      for (const unbind of unbinds) unbind();
    });
  });

  cleanup(() => {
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
  const chordLabel = () => formatChordParts(p.value).join(" ");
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
              class="h-7 px-2.5 rounded-[7px] border border-border bg-secondary hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1.5"
            >
              <If
                when={p.value.trim()}
                else={<Text class="text-[12px] font-medium text-foreground">{p.idleLabel ?? "Record Shortcut"}</Text>}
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
            onBlur={() => setRecording(false)}
            class="h-7 px-2.5 rounded-[7px] border border-primary-border bg-primary-soft flex-row items-center gap-1.5"
          >
            <Text class="text-[12px] font-medium text-primary">Press keys… (Esc)</Text>
          </View>
        </If>
        <If when={active()}>
          <Button
            testID={`${baseId()}-cancel`}
            accessibilityLabel="Cancel"
            onPress={stop}
            class="h-7 px-2 rounded-[7px] hover:bg-secondary focus-visible:bg-accent items-center justify-center"
          >
            <Text class="text-[12px] text-muted-foreground">Cancel</Text>
          </Button>
        </If>
        <If when={!active() && p.value.trim() && p.onClear}>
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
    await openUrl("x-apple.systempreferences:com.apple.Keyboard-Settings.extension");
  } catch {
    message.set("Open System Settings → Keyboard → Keyboard Shortcuts → Spotlight to unbind ⌘Space.");
  }
}

export function ToggleOnboarding() {
  const hasToggle = () => Object.values(values()?.hotkeys ?? {}).includes("bip.toggle");
  const saving = signal(false);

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
              Bip ships with no global shortcut by default. Use ⌘Space or record any custom chord. To use ⌘Space, disable Spotlight’s shortcut in Keyboard Shortcuts.
            </Text>
          </View>
        </View>
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            testID="onboarding-use-cmd-space"
            accessibilityLabel="Use ⌘Space"
            disabled={saving()}
            onPress={() => void bindToggle("cmd+space")}
            class="h-8 px-3 rounded-[8px] border border-primary-border bg-popover hover:bg-accent focus-visible:bg-accent flex-row items-center gap-2 disabled:opacity-50"
          >
            <Text class="text-[12px] font-medium text-foreground">Use ⌘Space</Text>
          </Button>
          <ChordRecorder
            id="onboarding-record"
            value=""
            idleLabel="Record Custom…"
            onRecord={chord => void bindToggle(chord)}
          />
          <Button
            testID="onboarding-keyboard-settings"
            accessibilityLabel="Open Keyboard Shortcuts"
            onPress={() => void openKeyboardSettings()}
            class="h-8 px-3 rounded-[8px] border border-border bg-secondary hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1.5"
          >
            <Icon name="external-link" size={12} tone="secondary" />
            <Text class="text-[12px] text-foreground">Keyboard Shortcuts…</Text>
          </Button>
        </View>
      </View>
    </If>
  );
}

export function Bindings(p: { links: boolean }) {
  const entry = assignment();
  const table = p.links ? "quicklinks" : "hotkeys";
  const defaults = (): Record<string, string> => p.links ? profile()?.sites ?? {} : {};
  const list = computed(() => ({ ...defaults(), ...values()?.[table] }));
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

  const conflicts = () => hotkeyConflicts(profile());

  // TOML keys are case-sensitive, even when two hotkey spellings mean the same chord.
  const name = () => key().trim().toLowerCase() === editing().toLowerCase() ? editing() : key().trim().toLowerCase();
  const keyError = () => {
    if (!name()) return "Enter a shortcut.";
    if (name() !== editing()) {
      const candidate = p.links ? name() : normalizeChord(name());
      const taken = Object.keys(list()).some(k => {
        if (!list()[k]) return false;
        const existing = p.links ? k.toLowerCase() : normalizeChord(k);
        return existing === candidate;
      });
      if (taken) return "That shortcut is already assigned. Edit or remove it first.";
    }
    return "";
  };
  const error = () => !tried() ? "" : keyError() || (!target().trim() ? p.links ? "Enter a URL template." : "Enter a command ID." : "");

  function edit(id = "") {
    tried.set(false);
    duplicate.set("");
    editing.set(id);
    key.set(id);
    target.set(id ? list()[id] || defaults()[id] || "" : p.links ? "" : command);
    if (id) {
      editor?.reveal({ animated: false });
      targetField?.focus();
    }
  }

  async function add() {
    if (saving()) return;
    tried.set(true);
    if (error()) return (keyError() ? keyField : targetField)?.focus();
    const id = name(), value = target().trim(), prev = editing(), before = profile();
    saving.set(true);
    await save(table, id, value);
    if (!p.links && prev && prev !== id && values()?.[table]?.[id] === value) {
      await save(table, prev, null);
    }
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

  const presetValue = () => COMMAND_PRESETS.some(opt => opt.value === target().trim()) ? target().trim() : null;

  return (
    <View class="gap-3.5" ref={ref => { editor = ref; }}>
      <If when={!p.links}>
        <ToggleOnboarding />
      </If>

      <If when={!p.links && conflicts().length > 0}>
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

      <View class={`${cardSurface} px-4 py-3 gap-3`}>
        <View class="flex-row items-center justify-between gap-2">
          <View class="flex-1 gap-0.5">
            <Text class="text-[13px] font-medium text-foreground">
              {editing() ? `Edit ${editing()}` : duplicate() ? `Duplicate ${duplicate()}` : p.links ? "Site shortcuts" : entry?.label ?? "Global shortcuts"}
            </Text>
            <Text class="text-[11px] text-muted-foreground">
              {p.links
                ? "Use {query} or {argument} for typed text, {date} for today, or {clipboard} for text you approve before opening an HTTPS link."
                : "Record a key combination or type a chord directly. In the launcher, select a result and press ⇧⌘, to assign a hotkey or alias."}
            </Text>
          </View>
          <If when={editing() || duplicate()}>
            <Control id="cancel-binding" label="Cancel" press={() => edit()} />
          </If>
        </View>

        <If when={!p.links}>
          <View class="flex-row flex-wrap items-center justify-between gap-2">
            <ChordRecorder
              id="record-shortcut"
              value={key()}
              idleLabel="Record Shortcut"
              onRecord={chord => {
                tried.set(false);
                key.set(chord);
              }}
              onClear={() => {
                if (editing()) void remove(editing());
                else key.set("");
              }}
            />
            <View class="w-[232px]">
              <Dropdown
                id="command-preset"
                label="Command preset"
                placeholder="Pick a command…"
                options={COMMAND_PRESETS}
                value={presetValue()}
                set={value => {
                  tried.set(false);
                  target.set(value);
                }}
              />
            </View>
          </View>
        </If>

        <View class="flex-row items-end gap-2">
          <View class={p.links ? "flex-row w-28" : "flex-row w-40"}>
            <Field
              id="binding-key"
              label={p.links ? "Shortcut" : "Hotkey"}
              example={p.links ? "docs" : "cmd+space"}
              value={key()}
              set={key.set}
              inputRef={ref => { keyField = ref; }}
              invalid={tried() && !!keyError()}
              submit={() => targetField?.focus()}
            />
          </View>
          <Field
            id="binding-target"
            label={p.links ? "URL template" : "Command ID"}
            example={p.links ? "https://example.com/{query}" : "bip.toggle"}
            value={target()}
            set={target.set}
            inputRef={ref => { targetField = ref; }}
            invalid={tried() && !target().trim()}
            submit={add}
          />
          <Control
            id="add-binding"
            label={p.links && editing() && name() !== editing() ? "Save as new" : "Save"}
            disabled={saving()}
            press={add}
          />
        </View>

        <If when={error()}>
          <Text class="text-destructive text-[12px]">{error()}</Text>
        </If>

        <If when={entry && !p.links && !editing()}>
          <View class="flex-row items-end gap-2 pt-1 border-t border-divider">
            <Field id="alias" label="Search alias" example="short alias" value={alias()} set={alias.set} submit={setAlias} />
            <Control id="set-alias" label="Set alias" press={setAlias} />
          </View>
        </If>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <If
          when={Object.keys(list()).length > 0}
          else={
            <View class="py-4 items-center">
              <Text class="text-[12px] text-muted-foreground">
                {p.links ? "No quicklinks yet." : "No global shortcuts assigned yet."}
              </Text>
            </View>
          }
        >
          <Each of={Object.keys(list())}>
            {(id, idx) => {
              const isLast = () => idx() === Object.keys(list()).length - 1;
              return (
                <If
                  when={p.links}
                  else={
                    <View class={`flex-row items-center min-h-12 gap-3 py-2 ${isLast() ? "" : "border-b border-divider"}`}>
                      <Keycaps chord={id()} id={`keycap-${id()}`} />
                      <View class="flex-1 gap-0.5">
                        <Text class="text-[13px] text-foreground line-clamp-1">{list()[id()] || "Disabled"}</Text>
                        <Text class="text-[11px] text-muted-foreground line-clamp-1">{id()}</Text>
                      </View>
                      <Control id={`edit-${id()}`} label="Edit" subject={id()} press={() => edit(id())} />
                      <Control
                        id={`remove-${id()}`}
                        label="Remove"
                        subject={id()}
                        disabled={saving()}
                        press={() => remove(id())}
                      />
                    </View>
                  }
                >
                  <Option title={id()} note={list()[id()] || "Disabled"} last={isLast()}>
                    <Control id={`edit-${id()}`} label="Edit" subject={id()} press={() => edit(id())} />
                    <Control
                      id={`remove-${id()}`}
                      label={Object.hasOwn(defaults(), id()) ? list()[id()] ? "Disable" : "Restore" : "Remove"}
                      subject={id()}
                      disabled={saving()}
                      press={() => remove(id())}
                    />
                  </Option>
                </If>
              );
            }}
          </Each>
        </If>
      </View>
    </View>
  );
}
