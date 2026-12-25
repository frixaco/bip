// Platform material helpers (structure adapted from Nex, MIT).
import { platform, token, type ViewStyle } from "nsh";
import type { Backdrop } from "nsh/desktop";

/** Window-level backdrop hint; macOS draws Liquid Glass on the rounded root view instead. */
export function windowBackdrop(focused: boolean, reduceTransparency: boolean): Backdrop {
  if (!focused || reduceTransparency) return "none";
  return platform.os === "windows" ? "popover" : "none";
}

/** Root surface material: Liquid Glass on macOS 26+ when focused, opaque tint otherwise. */
export function windowMaterial(focused: boolean, reduceTransparency: boolean): ViewStyle {
  if (!focused || reduceTransparency) {
    return {
      glassEffect: "none",
      backgroundColor: token("surface-opaque"),
    };
  }
  if (platform.os === "macos") {
    return {
      glassEffect: "regular",
      glassTintColor: token("surface"),
      backdropFilter: "blur(40px) saturate(145%)",
    };
  }
  if (platform.os === "windows") {
    return {
      backgroundColor: token("surface"),
    };
  }
  return {
    backgroundColor: token("surface-opaque"),
  };
}

/** Floating popover surface (⌘K panel, tooltips, ? shortcuts): opaque on Windows to avoid ghosting. */
export function frosted(opaque = false): ViewStyle {
  if (opaque || platform.os === "windows") {
    return { backgroundColor: token("popover") };
  }
  return {
    backgroundColor: token("popover"),
    backdropFilter: "blur(32px) saturate(145%)",
  };
}
