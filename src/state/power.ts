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
