import { setTheme, type Theme } from "nsh";
import { Bip } from "bip-native";

/** Apply live ~/.config/bip/theme.toml overrides (or restore compiled-in theme.json). */
export function applyTheme(): string | null {
  try {
    const merged = Bip.theme() as Theme | null;
    setTheme(merged ?? null);
    return null;
  } catch (error) {
    return `theme.toml: ${String(error)}`;
  }
}
