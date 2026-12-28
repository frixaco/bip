// Platform material helpers (structure adapted from Nex, MIT).
import { platform, token, type ViewStyle } from "nsh";
import type { Backdrop } from "nsh/desktop";

// A nonactivating Mac popup can take focus behind another app. Windows
// already raises it on focus and treats floating as always on top.
export function paletteWindowLevel(focusedPopup: boolean) {
  return platform.os === "macos" && focusedPopup ? "floating" : "normal";
}

/** Window-level backdrop hint; transparent DirectComposition / Liquid Glass handles rounded corners cleanly without square DWM bleed. */
export function windowBackdrop(_focused: boolean, _reduceTransparency: boolean): Backdrop {
  return "none";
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
  return {
    backgroundColor: token("surface-opaque"),
  };
}

/** Floating popover surface (⌘K panel, tooltips, ? shortcuts). */
export function frosted(opaque = false): ViewStyle {
  if (opaque) {
    return { backgroundColor: token("popover") };
  }
  return {
    backgroundColor: token("popover"),
    backdropFilter: "blur(32px) saturate(145%)",
  };
}
