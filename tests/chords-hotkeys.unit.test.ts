import { describe, expect, test } from "nsh/test";
import {
  encodeFileQuicklink,
  formatChordParts,
  keyEventToChord,
  normalizeChord,
} from "../src/state/chords";
import { actions } from "../src/state/commands";
import {
  canonicalChord,
  claimedChords,
  hotkeyConflicts,
  isClaimedByGlobalHotkey,
  suppressConflictingActions,
} from "../src/state/hotkeys";
import { formatShortcutHint } from "../src/ui/Controls";
import { WINDOWS_CAPABILITIES, withProfile } from "./harness/fixtures";

const BASE_EVENT = {
  key: "",
  code: "",
  modifiers: { shift: false, control: false, alt: false, platform: false, altGraph: false },
  repeat: false,
  defaultPrevented: false,
  cancelled: false,
  isComposing: false,
  timestamp: 0,
};

const keyEvent = (
  key: string,
  code: string,
  mods: Partial<typeof BASE_EVENT.modifiers> = {},
) => ({
  ...BASE_EVENT,
  key,
  code,
  modifiers: { ...BASE_EVENT.modifiers, ...mods },
});

describe("chords and hardware key events", () => {
  test("normalizeChord canonicalizes modifiers, whitespace, and key aliases", () => {
    expect(normalizeChord("Command + Shift + C")).toBe("shift+cmd+c");
    expect(normalizeChord("Command+Shift+KeyC")).toBe("shift+cmd+c");
    expect(normalizeChord("opt+1")).toBe("alt+1");
    expect(normalizeChord("opt+return")).toBe("alt+enter");
    expect(normalizeChord("cmd+plus")).toBe("cmd+=");
  });

  test("formatChordParts renders macOS and Windows keycaps", () => {
    expect(formatChordParts("cmd+space")).toEqual(["⌘", "Space"]);
    expect(formatChordParts("cmd+shift+c")).toEqual(["⇧", "⌘", "C"]);
    expect(formatChordParts("alt+2")).toEqual(["⌥", "2"]);
    expect(formatChordParts("cmd+enter")).toEqual(["⌘", "↵"]);
    expect(formatChordParts("cmd+up")).toEqual(["⌘", "↑"]);

    withProfile({ capabilities: WINDOWS_CAPABILITIES }, () => {
      expect(formatChordParts("cmd+space")).toEqual(["Win", "Space"]);
      expect(formatChordParts("ctrl+shift+c")).toEqual(["Ctrl", "Shift", "C"]);
      expect(formatChordParts("alt+2")).toEqual(["Alt", "2"]);
    });
  });

  test("keyEventToChord handles cancel, clear, modifier-only, reserved chords, and valid bindings", () => {
    expect(keyEventToChord(keyEvent("Escape", "Escape"))).toEqual({ cancelled: true });
    expect(keyEventToChord(keyEvent("Backspace", "Backspace"))).toEqual({ cleared: true });
    expect(keyEventToChord(keyEvent("Meta", "MetaLeft", { platform: true }))).toEqual({});
    expect(keyEventToChord(keyEvent("Shift", "ShiftLeft", { shift: true }))).toEqual({});

    expect(keyEventToChord(keyEvent("k", "KeyK")).error).toContain("Include a modifier key");
    expect(keyEventToChord(keyEvent("K", "KeyK", { shift: true })).error).toContain("Include a modifier key");
    expect(keyEventToChord(keyEvent("Tab", "Tab", { platform: true })).error).toContain("reserved for the App Switcher");
    expect(keyEventToChord(keyEvent("Tab", "Tab", { platform: true, shift: true })).error).toContain("reserved for the App Switcher");

    expect(keyEventToChord(keyEvent(" ", "Space", { platform: true }))).toEqual({ chord: "cmd+space" });
    expect(keyEventToChord(keyEvent("C", "KeyC", { platform: true, shift: true }))).toEqual({ chord: "shift+cmd+c" });
    expect(keyEventToChord(keyEvent("Enter", "Enter", { alt: true }))).toEqual({ chord: "alt+enter" });
    expect(keyEventToChord(keyEvent("ArrowUp", "ArrowUp", { control: true, platform: true }))).toEqual({ chord: "ctrl+cmd+up" });
    expect(keyEventToChord(keyEvent(",", "Comma", { platform: true }))).toEqual({ chord: "cmd+," });
    expect(keyEventToChord(keyEvent("Backspace", "", { platform: true }))).toEqual({ chord: "cmd+backspace" });
    expect(keyEventToChord(keyEvent("F13", "F13"))).toEqual({ chord: "f13" });
  });

  test("encodeFileQuicklink encodes POSIX, Windows drive, and UNC paths per RFC 8089", () => {
    expect(encodeFileQuicklink("/Users/me/My Notes.md")).toBe("file:///Users/me/My%20Notes.md");
    expect(encodeFileQuicklink("C:\\Users\\My Docs\\note #1.txt")).toBe("file:///C:/Users/My%20Docs/note%20%231.txt");
    expect(encodeFileQuicklink("D:/Work/Specs")).toBe("file:///D:/Work/Specs");
    expect(encodeFileQuicklink("\\\\fileserver\\shared\\my doc.pdf")).toBe("file://fileserver/shared/my%20doc.pdf");
  });

  test("formatShortcutHint adapts modifier glyphs on Windows and preserves macOS symbols", () => {
    withProfile({ capabilities: WINDOWS_CAPABILITIES }, () => {
      expect(formatShortcutHint("⌃⌘↵")).toBe("Ctrl+Alt+↵");
      expect(formatShortcutHint("⌘Return")).toBe("Ctrl+Enter");
      expect(formatShortcutHint("⌘↵")).toBe("Ctrl+↵");
      expect(formatShortcutHint("⇧⌘C")).toBe("Shift+Ctrl+C");
      expect(formatShortcutHint("⌥↵")).toBe("Alt+↵");
      expect(formatShortcutHint("⌃X")).toBe("Ctrl+X");
    });

    withProfile({ capabilities: { modifierStyle: "mac" } }, () => {
      expect(formatShortcutHint("⌃⌘↵")).toBe("⌃⌘↵");
      expect(formatShortcutHint("⌘Return")).toBe("⌘Return");
    });
  });
});

describe("global hotkey claims, conflict parsing, and action adaptation", () => {
  test("global [hotkeys] claims suppress colliding ⌘K shortcuts while preserving all actions", () => {
    expect(canonicalChord("Command+Shift+KeyC")).toBe("shift+cmd+c");
    expect(canonicalChord("shift+mod+c")).toBe("shift+cmd+c");
    expect(canonicalChord("Opt + Mod + C")).toBe("alt+cmd+c");
    expect(canonicalChord("cmd+shift+comma")).toBe("shift+cmd+,");
    expect(canonicalChord("shift+mod+,")).toBe("shift+cmd+,");

    const globalHotkeys = {
      "cmd+space": "bip.toggle",
      "Command+Shift+C": "clipboard.history",
      "opt+cmd+c": "cmd:custom",
      "shift+cmd+,": "bip.settings",
    };

    const claimed = claimedChords(globalHotkeys);
    expect(claimed.has("cmd+space")).toBe(true);
    expect(claimed.has("shift+cmd+c")).toBe(true);
    expect(claimed.has("alt+cmd+c")).toBe(true);
    expect(claimed.has("shift+cmd+,")).toBe(true);

    expect(isClaimedByGlobalHotkey("shift+mod+c", globalHotkeys)).toBe(true);
    expect(isClaimedByGlobalHotkey("alt+mod+c", globalHotkeys)).toBe(true);
    expect(isClaimedByGlobalHotkey("shift+mod+,", globalHotkeys)).toBe(true);
    expect(isClaimedByGlobalHotkey("mod+y", globalHotkeys)).toBe(false);
    expect(isClaimedByGlobalHotkey(undefined, globalHotkeys)).toBe(false);

    const baseActions = actions([
      "reveal",
      "open",
      "copy-file",
      "bundle",
      "path",
      "assign",
      "quick-look",
      "trash",
      "unknown-future-action",
    ]);
    expect(baseActions.map(a => a.id)).not.toContain("unknown-future-action");
    expect(baseActions.find(a => a.id === "copy-file")?.shortcut).toBe("shift+mod+c");
    expect(baseActions.find(a => a.id === "bundle")?.shortcut).toBe("shift+mod+c");

    const suppressed = suppressConflictingActions(baseActions, globalHotkeys);
    expect(suppressed.map(a => a.id)).toEqual(baseActions.map(a => a.id));
    expect(suppressed.find(a => a.id === "copy-file")?.shortcut).toBeUndefined();
    expect(suppressed.find(a => a.id === "bundle")?.shortcut).toBeUndefined();
    expect(suppressed.find(a => a.id === "path")?.shortcut).toBeUndefined();
    expect(suppressed.find(a => a.id === "assign")?.shortcut).toBeUndefined();
    expect(suppressed.find(a => a.id === "reveal")?.shortcut).toBe("enter");
    expect(suppressed.find(a => a.id === "open")?.shortcut).toBe("mod+enter");
    expect(suppressed.find(a => a.id === "quick-look")?.shortcut).toBe("mod+y");
    expect(suppressed.find(a => a.id === "trash")?.shortcut).toBe("ctrl+x");

    const untouched = suppressConflictingActions(baseActions, {});
    expect(untouched.find(a => a.id === "copy-file")?.shortcut).toBe("shift+mod+c");
    expect(untouched.find(a => a.id === "path")?.shortcut).toBe("alt+mod+c");
  });

  test("actions filter macOS-only items and remap labels and mod suppression on Windows", () => {
    withProfile({ capabilities: WINDOWS_CAPABILITIES }, () => {
      const fileActions = actions(["reveal", "open", "quick-look", "contents", "copy-file", "trash"]);
      expect(fileActions.map(a => a.id)).toEqual(["reveal", "open", "copy-file", "trash"]);
      expect(fileActions.find(a => a.id === "reveal")?.label).toBe("Show in Explorer");
      expect(fileActions.find(a => a.id === "trash")?.label).toBe("Move to Recycle Bin");
      expect(fileActions.find(a => a.id === "copy-file")?.shortcut).toBe("shift+mod+c");

      const suppressed = suppressConflictingActions(fileActions, {
        "ctrl+shift+c": "clipboard.history",
      });
      expect(suppressed.find(a => a.id === "copy-file")?.shortcut).toBeUndefined();
    });
  });

  test("hotkeyConflicts deduplicates structured conflicts and parses legacy binding strings", () => {
    const deduped = hotkeyConflicts({
      hotkeyConflicts: [
        { action: "bip.toggle", chord: "cmd+space", reason: "already in use" },
        { action: "bip.toggle", chord: "Command+Space", reason: "already in use" },
        { action: "clipboard.history", chord: "cmd+shift+c", reason: "reserved by system" },
      ],
      bindings: ["cmd+space: already in use"],
      shortcutError: "cmd+space: already in use",
    });
    expect(deduped).toEqual([
      { action: "bip.toggle", chord: "cmd+space", reason: "already in use" },
      { action: "clipboard.history", chord: "cmd+shift+c", reason: "reserved by system" },
    ]);

    const legacy = hotkeyConflicts({
      values: { hotkeys: { "cmd+space": "bip.toggle", "cmd+shift+c": "clipboard.history" } },
      bindings: [
        "cmd+shift+c: reserved by system",
        "Register hotkeys on the main thread",
      ],
      shortcutError: "cmd+space: already in use",
    });
    expect(legacy).toEqual([
      { action: "bip.toggle", chord: "cmd+space", reason: "already in use" },
      { action: "clipboard.history", chord: "cmd+shift+c", reason: "reserved by system" },
      { action: "", chord: "", reason: "Register hotkeys on the main thread" },
    ]);
  });
});
