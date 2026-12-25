import { signal } from "nsh";
import { Bip } from "bip-native";

type Status = {
  active: boolean; paused: boolean; source: string; remaining: number | null; label: string;
  lid: boolean; lidReady: boolean; withheld: boolean; warning?: string; accessibility: boolean;
};

export const power = signal<Status>({
  active: false, paused: false, source: "", remaining: null, label: "Off",
  lid: false, lidReady: false, withheld: false, accessibility: false,
});

const PRESET_SECONDS: Record<string, number> = {
  "30m": 30 * 60,
  "1h": 60 * 60,
  "2h": 2 * 60 * 60,
  "4h": 4 * 60 * 60,
};

const LABEL_TO_PRESET: Record<string, string> = {
  "30m": "30m",
  "1h": "1h",
  "2h": "2h",
  "4h": "4h",
  "∞": "forever",
};

export function activeAwakePreset(
  status: Pick<Status, "active" | "remaining" | "label">,
  chosen?: string | null,
): string | null {
  if (!status.active) return null;
  if (status.label in LABEL_TO_PRESET) return LABEL_TO_PRESET[status.label];
  if (status.remaining === null) return "forever";
  if (!Number.isFinite(status.remaining) || status.remaining <= 0) return null;
  if (chosen && chosen in PRESET_SECONDS && status.remaining <= PRESET_SECONDS[chosen]) {
    return chosen;
  }
  if (status.remaining <= PRESET_SECONDS["30m"]) return "30m";
  if (status.remaining <= PRESET_SECONDS["1h"]) return "1h";
  if (status.remaining <= PRESET_SECONDS["2h"]) return "2h";
  if (status.remaining <= PRESET_SECONDS["4h"]) return "4h";
  return null;
}

// A tick requested before a click must not overwrite the click's result.
let pending = Promise.resolve();
export function runPower(action: string, value?: string) {
  const task = pending.then(async () => {
    const method = `power.${action}`;
    const state = await Bip.request(value === undefined ? { method } : { method, value }) as Status | null;
    if (state) power.set(state);
  });
  pending = task.catch(() => {});
  return task;
}
