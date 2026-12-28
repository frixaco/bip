import { describe, expect, test } from "nsh/test";
import {
  fileSize,
  formatUpdateBadge,
  matchesRoot,
  matchesUpdateQuery,
  recentQuery,
  resolveScriptIcon,
  scopeName,
} from "../src/palette/fileUtils";
import { parseUnplugDelaySeconds } from "../src/settings/KeepAwake";
import { clampSettingsOrigin, parseSettingsPosition } from "../src/settings/Settings";
import { displayForPointer, paletteOrigin, parseDurationMs } from "../src/state/profile";

describe("file search, script icons, and update formatting", () => {
  test("matchesRoot enforces path boundaries and expands home prefixes safely", () => {
    expect(matchesRoot("/Users/a/proj/file.txt", "/Users/a/proj")).toBe(true);
    expect(matchesRoot("/Users/a/proj", "/Users/a/proj")).toBe(true);
    expect(matchesRoot("/Users/a/proj2/file.txt", "/Users/a/proj")).toBe(false);
    expect(matchesRoot("/Users/a/proj2", "/Users/a/proj")).toBe(false);
    expect(matchesRoot("/Users/alice/Documents/a.md", "~")).toBe(true);
    expect(matchesRoot("/home/bob/notes.md", "~")).toBe(true);
    expect(matchesRoot("/Volumes/Backup/a.md", "~")).toBe(false);
    expect(matchesRoot("/tmp/scratch.txt", "~")).toBe(false);
    expect(matchesRoot("/Users/alice/Documents/a.md", "~/Documents")).toBe(true);
    expect(matchesRoot("/Users/alice/Documents2/a.md", "~/Documents")).toBe(false);
    expect(matchesRoot("/Users/alice/Work/Documents/a.md", "~/Documents")).toBe(false);
    expect(matchesRoot("/Volumes/Drive/Documents/a.md", "~/Documents")).toBe(false);
    expect(matchesRoot("C:\\Users\\alice\\Docs\\a.md", "~/Docs")).toBe(true);
    expect(matchesRoot("/any/path", "all")).toBe(true);
  });

  test("resolveScriptIcon classifies emoji, monochrome names, aliases, image paths, and fallbacks", () => {
    const tinyPng = "data:image/png;base64,iVBORw0KGgo=";
    expect(resolveScriptIcon("🚀")).toEqual({ kind: "emoji", text: "🚀" });
    expect(resolveScriptIcon("terminal")).toEqual({ kind: "icon", name: "terminal" });
    expect(resolveScriptIcon("rocket")).toEqual({ kind: "icon", name: "sparkles" });
    expect(resolveScriptIcon("globe.americas")).toEqual({ kind: "icon", name: "globe" });
    expect(resolveScriptIcon("network")).toEqual({ kind: "icon", name: "globe" });
    expect(resolveScriptIcon("custom-unknown")).toEqual({ kind: "icon", name: "terminal" });
    expect(resolveScriptIcon("/Users/demo/.config/bip/commands/icons/helium.png")).toEqual({
      kind: "image",
      src: "/Users/demo/.config/bip/commands/icons/helium.png",
    });
    expect(resolveScriptIcon("badge.svg")).toEqual({ kind: "image", src: "badge.svg" });
    expect(resolveScriptIcon(undefined)).toBeNull();
    expect(resolveScriptIcon(tinyPng)).toEqual({ kind: "image", src: tinyPng });
  });

  test("fileSize, scopeName, recentQuery, and update helpers format edge cases", () => {
    expect(fileSize(undefined)).toBeUndefined();
    expect(fileSize(0)).toBe("0 bytes");
    expect(fileSize(1)).toBe("1 byte");
    expect(fileSize(999)).toBe("999 bytes");
    expect(fileSize(1500)).toBe("1.5 KB");
    expect(fileSize(68400)).toBe("68.4 KB");
    expect(fileSize(2_500_000)).toBe("2.5 MB");

    expect(scopeName("~")).toBe("Home");
    expect(scopeName("~/Documents/")).toBe("Documents");
    expect(scopeName("C:\\Users\\demo\\Projects\\")).toBe("Projects");

    expect(recentQuery({
      id: "calc.history:1",
      label: "15% tip on $8 = 9.20 USD",
      kind: "Calculation",
      group: "Recent",
      actions: ["copy"],
      target: "9.20 USD",
    })).toBe("15% tip on $8");

    expect(matchesUpdateQuery("up")).toBe(false);
    expect(matchesUpdateQuery("upd")).toBe(true);
    expect(matchesUpdateQuery("restart")).toBe(true);
    expect(matchesUpdateQuery("patch")).toBe(true);
    expect(matchesUpdateQuery("safari")).toBe(false);

    expect(formatUpdateBadge({ kind: "package", version: "0.1.0", build: 42 })).toBe("Patch #42");
    expect(formatUpdateBadge({ kind: "app", version: "0.3.0" })).toBe("v0.3.0");
    expect(formatUpdateBadge({ kind: "app", version: "v0.3.0" })).toBe("v0.3.0");
  });
});

describe("durations and multi-monitor window geometry", () => {
  test("parseDurationMs and parseUnplugDelaySeconds handle whitespace, units, and invalid strings", () => {
    expect(parseDurationMs("0s")).toBe(0);
    expect(parseDurationMs(" 30s ")).toBe(30_000);
    expect(parseDurationMs("500 ms")).toBe(500);
    expect(parseDurationMs("2M")).toBe(120_000);
    expect(parseDurationMs("1h")).toBe(3_600_000);
    expect(parseDurationMs("1d")).toBe(86_400_000);
    expect(parseDurationMs(undefined)).toBe(30_000);
    expect(parseDurationMs("")).toBe(30_000);
    expect(parseDurationMs("30w")).toBe(30_000);
    expect(parseDurationMs("bogus")).toBe(30_000);
    expect(parseDurationMs("30")).toBe(30_000);
    expect(Number.isNaN(parseDurationMs("invalid"))).toBe(false);

    expect(parseUnplugDelaySeconds("2m")).toBe(120);
    expect(parseUnplugDelaySeconds("15s")).toBe(15);
    expect(parseUnplugDelaySeconds("1h")).toBe(3600);
    expect(parseUnplugDelaySeconds("")).toBe(0);
    expect(parseUnplugDelaySeconds(undefined)).toBe(0);
    expect(parseUnplugDelaySeconds("bogus")).toBe(0);
  });

  test("displayForPointer and paletteOrigin handle negative coordinates, edges, clamping, and fallbacks", () => {
    const primary = {
      id: "primary",
      primary: true,
      bounds: { origin: { x: 0, y: 0 }, size: { width: 1512, height: 982 } },
      visibleBounds: { origin: { x: 0, y: 37 }, size: { width: 1512, height: 870 } },
    };
    const left = {
      id: "left",
      primary: false,
      bounds: { origin: { x: -1920, y: 0 }, size: { width: 1920, height: 1080 } },
      visibleBounds: { origin: { x: -1920, y: 25 }, size: { width: 1920, height: 1055 } },
    };
    const above = {
      id: "above",
      primary: false,
      bounds: { origin: { x: 0, y: -1080 }, size: { width: 1920, height: 1080 } },
      visibleBounds: { origin: { x: 0, y: -1055 }, size: { width: 1920, height: 1055 } },
    };
    const all = [primary, left, above];

    expect(displayForPointer(all, { x: -900, y: 500 })?.id).toBe("left");
    expect(paletteOrigin(left.visibleBounds, { width: 748, height: 476 })).toEqual({
      x: -1920 + Math.round((1920 - 748) / 2),
      y: Math.round(25 + 1055 * 0.18),
    });

    expect(displayForPointer(all, { x: 400, y: -200 })?.id).toBe("above");
    expect(paletteOrigin(above.visibleBounds, { width: 748, height: 476 })).toEqual({
      x: Math.round((1920 - 748) / 2),
      y: Math.round(-1055 + 1055 * 0.18),
    });

    expect(displayForPointer(all, { x: 1920, y: -1080 })?.id).toBe("above");
    expect(displayForPointer(all, null)?.id).toBe("primary");
    expect(displayForPointer(all, { x: Number.NaN, y: 10 })?.id).toBe("primary");

    const shortArea = { origin: { x: 0, y: 24 }, size: { width: 800, height: 500 } };
    expect(paletteOrigin(shortArea, { width: 748, height: 476 })).toEqual({ x: 26, y: 48 });
    expect(paletteOrigin(undefined, { width: 748, height: 476 })).toBe("center");
  });

  test("parseSettingsPosition and clampSettingsOrigin keep Settings inside visible display bounds", () => {
    const primary = {
      id: "primary",
      primary: true,
      bounds: { origin: { x: 0, y: 0 }, size: { width: 1512, height: 982 } },
      visibleBounds: { origin: { x: 0, y: 37 }, size: { width: 1512, height: 870 } },
    };
    const external = {
      id: "external",
      primary: false,
      bounds: { origin: { x: 1512, y: 0 }, size: { width: 1920, height: 1080 } },
      visibleBounds: { origin: { x: 1512, y: 25 }, size: { width: 1920, height: 1055 } },
    };

    expect(parseSettingsPosition(null)).toBeNull();
    expect(parseSettingsPosition("not-json")).toBeNull();
    expect(parseSettingsPosition(JSON.stringify({ x: "bad", y: 10 }))).toBeNull();
    expect(parseSettingsPosition(JSON.stringify({ x: 140, y: 80 }))).toEqual({ x: 140, y: 80 });

    expect(clampSettingsOrigin({ x: 200, y: 120 }, [primary])).toEqual({ x: 200, y: 120 });
    expect(clampSettingsOrigin({ x: 1800, y: 140 }, [primary, external])).toEqual({ x: 1800, y: 140 });
    expect(clampSettingsOrigin({ x: 1800, y: 140 }, [primary])).toEqual({ x: 1512 - 920, y: 140 });
    expect(clampSettingsOrigin({ x: -300, y: -100 }, [primary])).toEqual({ x: 0, y: 37 });
    expect(clampSettingsOrigin({ x: 1400, y: 800 }, [primary])).toEqual({
      x: 1512 - 920,
      y: 37 + 870 - 600,
    });
    expect(clampSettingsOrigin(null, [primary])).toBe("center");
    expect(clampSettingsOrigin({ x: 100, y: 100 }, [])).toBe("center");
  });
});
