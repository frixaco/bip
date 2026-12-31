import { Path2D } from "nsh";
import { describe, expect, test } from "nsh/test";
import {
  entryGroup,
  entryLabel,
  formatCopied,
  formatMeta,
  hexColor,
  kindIcon,
  relativeAge,
  sourceMeta,
  type Entry,
} from "../src/features/clipboard/types";
import { speakerIcon } from "../src/features/mixer";
import { parseHud, resolveHud } from "../src/island";
import { activityStatus, layoutRows } from "../src/island/Expanded";
import { commands } from "../src/state/commands";
import { actionIcon, isDestructiveAction, orderActions } from "../src/ui";
import { DEFAULT_SHORTCUTS, LENSES } from "../src/ui/Controls";
import { ICON_NAMES, ICON_PATHS } from "../src/ui/Icons";
import { CLOCK_SWEEP_INSTANTS, FIXED_TIME } from "./harness/clock";

const EXPECTED_ICONS = [
  "search", "clipboard", "volume", "volume-mute", "volume-boost", "folder", "file",
  "terminal", "server", "calculator", "coffee", "sun", "moon", "sparkles", "keyboard",
  "lock", "unlock", "gear", "help", "eye", "copy", "paste", "trash", "pin", "star",
  "check", "x", "chevron-down", "chevron-right", "arrow-left", "external-link", "play",
  "stop", "refresh", "plus", "minus", "drag", "globe", "hash", "edit", "share", "puzzle",
  "power", "sliders", "info", "alert", "download", "image", "link", "mail", "palette", "grid",
] as const;

describe("UI icon catalog and action ordering", () => {
  test("Icon catalog defines all 52 required vector icons with valid Path2D syntax and 5 lenses", () => {
    expect(ICON_NAMES.length).toBeGreaterThanOrEqual(52);
    for (const name of EXPECTED_ICONS) {
      expect(ICON_NAMES).toContain(name);
    }
    for (const name of ICON_NAMES) {
      const paths = ICON_PATHS[name];
      expect(paths.length).toBeGreaterThan(0);
      for (const d of paths) {
        expect(() => new Path2D(d)).not.toThrow();
      }
    }
    expect(LENSES.map(l => l.label)).toEqual(["All", "Clipboard", "Mixer", "Files", "Servers"]);
    expect(DEFAULT_SHORTCUTS.length).toBeGreaterThan(0);
  });

  test("actionIcon, isDestructiveAction, and orderActions cover every Bip command id", () => {
    const explicit: Record<string, string> = {
      copy: "copy", "copy-raw": "hash", unformatted: "hash", paste: "paste", keep: "paste",
      "paste-plain": "hash", "paste-png": "image", "copy-image-text": "copy", rename: "edit",
      filter: "sliders", disable: "power", enable: "play", permissions: "gear", request: "unlock",
      "paste-tone": "palette", "copy-tone": "palette", code: "hash", keywords: "edit",
      globe: "globe", pause: "pause", previous: "previous", next: "next", extend: "plus",
      open: "external-link", reveal: "folder", "quick-look": "eye", pin: "pin",
      favorite: "star", edit: "edit", share: "share", restart: "refresh", quit: "stop", stop: "stop",
    };
    for (const [id, icon] of Object.entries(explicit)) {
      expect(actionIcon(id)).toBe(icon);
    }
    for (const id of Object.keys(commands)) {
      expect(actionIcon(id)).not.toBe("chevron-right");
    }
    for (const id of ["trash", "uninstall", "delete", "delete-all", "delete-link", "range", "force-quit", "clear-history", "remove"]) {
      expect(isDestructiveAction(id)).toBe(true);
      expect(actionIcon(id)).toBe("trash");
    }

    const ordered = orderActions([
      { id: "open", label: "Open", shortcut: "enter" },
      { id: "trash", label: "Move to Trash", shortcut: "ctrl+x" },
      { id: "copy", label: "Copy", shortcut: "mod+c" },
      { id: "range", label: "Delete Range", shortcut: "mod+d" },
      { id: "pin", label: "Pin", shortcut: "mod+." },
      { id: "clear-history", label: "Clear History", shortcut: "shift+mod+backspace" },
    ]);
    expect(ordered.map(i => i.id)).toEqual(["open", "copy", "pin", "trash", "range", "clear-history"]);
    expect(ordered.every(i => i.shortcut === undefined)).toBe(true);
  });
});

describe("Island HUD, tile packing, and Mixer icons", () => {
  test("parseHud, resolveHud, layoutRows, and activityStatus handle all edge cases", () => {
    expect(parseHud("Volume", "68%")).toEqual({
      kind: "level", icon: "volume", percent: 68, value: "68%", label: "Volume 68%",
    });
    expect(parseHud("Volume", "Muted")).toEqual({
      kind: "level", icon: "volume-mute", percent: 0, value: "Muted", label: "Volume Muted",
    });
    expect(parseHud("Brightness", "80%")).toEqual({
      kind: "level", icon: "sun", percent: 80, value: "80%", label: "Brightness 80%",
    });
    expect(parseHud("Copied", "✓")).toEqual({
      kind: "notice", icon: "check", title: "Copied", detail: "", label: "Copied",
    });

    expect(resolveHud({ title: "Volume", detail: "50%" }, false)).toBeUndefined();
    expect(resolveHud({ title: "Brightness", detail: "80%" }, false)).toBeUndefined();
    expect(resolveHud({ title: "Copied", detail: "✓" }, false)).toEqual({
      kind: "notice", icon: "check", title: "Copied", detail: "", label: "Copied",
    });
    expect(resolveHud({ title: "Volume", detail: "50%" }, true)?.kind).toBe("level");

    const extensions = new Map<string, "half" | "full">([
      ["ai-usage/limits", "half"],
      ["amp/threads", "half"],
      ["custom/banner", "full"],
    ]);
    expect(layoutRows(["ai-usage/limits", "servers", "shelf"], { servers: true, shelf: true, extensions }))
      .toEqual([["ai-usage/limits", "servers"], ["shelf"]]);
    expect(layoutRows(["shelf", "servers", "ai-usage/limits"], { servers: true, shelf: true, extensions }))
      .toEqual([["shelf"], ["servers", "ai-usage/limits"]]);
    expect(layoutRows(["ai-usage/limits", "amp/threads", "custom/banner", "servers"], { servers: true, shelf: false, extensions }))
      .toEqual([["ai-usage/limits", "amp/threads"], ["custom/banner"], ["servers"]]);
    expect(layoutRows(["ai-usage/limits", "custom/banner", "amp/threads"], { servers: false, shelf: false, extensions }))
      .toEqual([["ai-usage/limits"], ["custom/banner"], ["amp/threads"]]);
    expect(layoutRows(["ai-usage/limits", "servers", "shelf"], { servers: true, shelf: false, extensions: new Map() }))
      .toEqual([["servers"]]);
    expect(layoutRows(["ai-usage/limits", "amp/threads", "servers"], {
      servers: false, shelf: false, extensions: new Map([["ai-usage/limits", "half"]]),
    })).toEqual([["ai-usage/limits"]]);
    expect(layoutRows(["ai-usage/limits", "ai-usage/limits", "shelf", "shelf"], { servers: false, shelf: true, extensions }))
      .toEqual([["ai-usage/limits"], ["shelf"]]);

    expect(activityStatus({ id: "1", title: "Build", progress: 0.42, when: null, finished: false })).toBe("42%");
    expect(activityStatus({ id: "2", title: "Done", progress: null, when: null, finished: true })).toBe("Done");
    expect(activityStatus({ id: "3", title: "Amp", progress: null, when: null, finished: false, agent: "waiting" })).toBe("Needs approval");
  });

  test("speakerIcon reflects mute, zero, normal, and boost states", () => {
    expect(speakerIcon(true, 130, true)).toEqual({ name: "volume-mute", tone: "destructive" });
    expect(speakerIcon(false, 0, true)).toEqual({ name: "volume-mute", tone: "muted" });
    expect(speakerIcon(false, 0, false)).toEqual({ name: "volume-mute", tone: "muted" });
    expect(speakerIcon(false, 85, true)).toEqual({ name: "volume", tone: "secondary" });
    expect(speakerIcon(false, 100, true)).toEqual({ name: "volume", tone: "secondary" });
    expect(speakerIcon(false, 130, true)).toEqual({ name: "volume-boost", tone: "primary" });
    expect(speakerIcon(false, 130, false)).toEqual({ name: "volume", tone: "secondary" });
  });
});

describe("Clipboard formatting and deterministic calendar checks", () => {
  const baseEntry = (overrides: Partial<Entry> = {}): Entry => ({
    id: 1,
    kind: "text",
    preview: "hello world",
    image: null,
    files: [],
    name: "",
    has_png: false,
    missing: false,
    pinned: false,
    copied_at: Math.floor(FIXED_TIME / 1000) - 120,
    source: "com.superlogical.rex",
    ...overrides,
  });

  test("entryLabel, formatMeta, hexColor, kindIcon, and sourceMeta format every entry kind", () => {
    expect(kindIcon("files")).toBe("file");
    expect(kindIcon("link")).toBe("link");
    expect(kindIcon("email")).toBe("mail");
    expect(kindIcon("image")).toBe("image");
    expect(kindIcon("color")).toBe("palette");
    expect(kindIcon("text")).toBe("clipboard");

    expect(hexColor("#E85D3F")).toBe("#E85D3F");
    expect(hexColor("#fff")).toBe("#fff");
    expect(hexColor("not-a-color")).toBeNull();
    expect(hexColor("#12345")).toBeNull();

    expect(entryLabel(baseEntry({ name: "Custom Name" }))).toBe("Custom Name");
    expect(entryLabel(baseEntry({ kind: "files", files: ["/tmp/a.md", "/tmp/b.md"] }))).toBe("2 Files · a.md");
    expect(entryLabel(baseEntry({ preview: "   " }))).toBe("Whitespace");

    expect(formatMeta(baseEntry())).toBe("Plain Text · 11 chars");
    expect(formatMeta(baseEntry({ kind: "color", preview: "#E85D3F" }))).toBe("Color");
    expect(formatMeta(baseEntry({ kind: "files", files: ["/a", "/b"] }))).toBe("2 Files");
    expect(sourceMeta(baseEntry())).toBe("Rex");
    expect(sourceMeta(baseEntry({ source: "com.figma.Desktop" }))).toBe("Figma");
  });

  test("relativeAge, entryGroup, and formatCopied stay deterministic across year-end, leap day, and DST", () => {
    for (const instant of CLOCK_SWEEP_INSTANTS) {
      const nowSec = Math.floor(instant.ms / 1000);
      expect(relativeAge(nowSec - 15, instant.ms)).toBe("now");
      expect(relativeAge(nowSec - 5 * 60, instant.ms)).toBe("5m");
      expect(relativeAge(nowSec - 3 * 3600, instant.ms)).toBe("3h");
      expect(relativeAge(nowSec - 2 * 86400, instant.ms)).toBe("2d");

      expect(entryGroup(baseEntry({ pinned: true, copied_at: nowSec - 86400 * 5 }), instant.ms)).toBe("Pinned");
      expect(entryGroup(baseEntry({ copied_at: nowSec - 60 }), instant.ms)).toBe("Today");
      expect(entryGroup(baseEntry({ copied_at: nowSec - 86400 * 3 }), instant.ms)).toBe("Earlier");

      expect(formatCopied(nowSec - 30, instant.ms)).toMatch(/^Today, \d\d:\d\d$/);
      expect(formatCopied(nowSec - 86400, instant.ms)).toMatch(/^Yesterday, \d\d:\d\d$/);
    }
  });
});
