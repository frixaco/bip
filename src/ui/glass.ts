// Platform material helpers (structure adapted from Nex, MIT).
import { colorScheme, platform, token, type ViewStyle } from "nsh";
import { profile } from "../state/profile";

// A nonactivating Mac popup can take focus behind another app. Windows
// already raises it on focus and treats floating as always on top.
export function paletteWindowLevel(focusedPopup: boolean) {
  return platform.os === "macos" && focusedPopup ? "floating" : "normal";
}

const useGlass = () => platform.os === "macos" && !profile()?.reduceTransparency;

// Regular glass turns pale in light appearance, but the Island always has white text on black.
export function islandGlass(): ViewStyle {
  if (!useGlass()) {
    return { glassEffect: "none", backgroundColor: token("island-control") };
  }
  return {
    glassEffect: "clear",
    glassTintColor: token("island-glass"),
    boxShadow: "inset 0 0 0 0.5px rgba(255,255,255,0.24), inset 0 1px 2px rgba(255,255,255,0.10)",
  };
}

/** Floating controls only. A fill or a border over native glass hides its tint or doubles its rim. */
export function frosted(): ViewStyle {
  const boxShadow = colorScheme() === "dark"
    ? "0 0 0 0.5px rgba(0,0,0,0.48), 0 6px 20px rgba(0,0,0,0.42), inset 0 0 0 0.5px rgba(255,255,255,0.14)"
    : "0 0 0 0.5px rgba(0,0,0,0.16), 0 6px 20px rgba(0,0,0,0.10)";
  if (!useGlass()) {
    return { boxShadow, glassEffect: "none", backgroundColor: token("popover"), borderWidth: 1, borderColor: token("border") };
  }
  return {
    boxShadow,
    backgroundColor: "transparent",
    glassEffect: "regular",
    glassTintColor: token("surface"),
  };
}
