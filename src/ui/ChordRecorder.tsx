import { Text, View, cleanup, computed, effect, keymap, signal, type KeyEvent, type ViewRef } from "nsh";
import { Button } from "nsh/base";
import { Bip } from "bip-native";
import { formatChordParts, keyEventToChord, normalizeChord } from "../state/chords";
import { capabilities } from "../state/profile";
import { Icon } from "./Icons";

const activeRecorder = signal<symbol | null>(null);
const activeCaptureHandler: { current: ((chord: string) => void) | null } = { current: null };

export const recordingShortcut = computed(() => activeRecorder() !== null);

export function clearRecording() {
  if (activeRecorder() !== null) activeRecorder.set(null);
}

export function deliverCapturedShortcut(chord: string): void {
  activeCaptureHandler.current?.(chord);
}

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
    const bindOne = (stroke: string, handler: () => void) => {
      try {
        unbinds.push(keymap.bind(stroke, handler, { when: "always", overFocused: true }));
      } catch {
        // Ignore if a keymap binding cannot be registered in this environment.
      }
    };
    bindOne("escape", () => stop());
    bindOne("backspace", () => { stop(); p.onClear?.(); });
    bindOne("delete", () => { stop(); p.onClear?.(); });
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
