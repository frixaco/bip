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

// Codex can prefix the time window with a model name and report fractional usage.
// Keep the exact reading in the tooltip. Don't round up to a warning or a full quota.
export function limitLabel(limit: Limit, compact: boolean) {
  const window = limit.name.match(/(?:^| )(\d+[mhd])$/)?.[1] ?? limit.name;
  const percent = limit.used > 0 && limit.used < 0.1 ? "<0.1%" : `${Math.floor(limit.used * 10) / 10}%`;
  return compact ? { label: window, detail: percent } : { label: `${window} ${percent}`, detail: resetTime(limit.reset) };
}

export function resetTime(seconds: number | null) {
  if (seconds === null) return "Not started";
  const date = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getMonth() + 1}/${date.getDate()} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
