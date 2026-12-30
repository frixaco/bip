import { effect, signal, untracked } from "nsh";

// Window.focus() shows the existing window with its last keyboard target,
// which can be a button. autoFocus only runs when a field first mounts.
const request = signal(0);

export function focusPaletteInput() {
  request.update(n => n + 1);
}

export function focusOnPaletteOpen(activeField: () => { focus(): void } | undefined) {
  effect(() => {
    request();
    untracked(() => activeField()?.focus());
  });
}
