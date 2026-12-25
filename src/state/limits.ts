export type Limit = { name: string; used: number; reset: number | null };

export const usageProviders = [
  { id: "codex", name: "Codex", shortcut: "mod+1" },
  { id: "antigravity", name: "Antigravity", shortcut: "mod+2" },
];

export function limitStatus(error: unknown) {
  const message = String(error);
  if (message.includes("timed out")) return "Timed out";
  if (message.includes("login and plan")) return "Check login";
  return "Unavailable";
}

export function remainingPercent(used: number) {
  if (!Number.isFinite(used)) return 0;
  return Math.max(0, Math.min(100, 100 - used));
}

// Never overstate remaining quota: 0.01% used is 99.9% remaining, not 100%;
// 99.98% used is <0.1% remaining rather than 0% or 0.1%.
export function remainingText(used: number) {
  const left = remainingPercent(used);
  if (left <= 0) return "0%";
  if (left < 0.1) return "<0.1%";
  return `${Math.floor(left * 10 + 1e-9) / 10}%`;
}

export function remainingRingText(used: number) {
  const left = remainingPercent(used);
  if (left <= 0) return "0%";
  if (left < 1) return "<1%";
  return `${Math.floor(left + 1e-9)}%`;
}

export function limitWindow(name: string) {
  return name.match(/(?:^| )(\d+[mhd])$/)?.[1] ?? name;
}

// Codex can prefix the time window with a model name and report fractional usage.
// Keep the exact remaining reading in the tooltip. Never round up remaining quota.
export function limitLabel(limit: Limit, compact: boolean) {
  const window = limitWindow(limit.name);
  const percent = remainingText(limit.used);
  return compact ? { label: window, detail: percent } : { label: `${window} ${percent}`, detail: resetTime(limit.reset) };
}

export function resetTime(seconds: number | null) {
  if (seconds === null || !Number.isFinite(seconds)) return "Not started";
  const date = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getMonth() + 1}/${date.getDate()} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
