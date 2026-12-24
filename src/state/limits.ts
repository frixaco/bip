export type Limit = { name: string; used: number; reset: number | null };

export const usageProviders = [
  { id: "codex", name: "Codex", shortcut: "mod+1" },
  { id: "antigravity", name: "Antigravity", shortcut: "mod+2" },
];

export function resetTime(seconds: number | null) {
  if (seconds === null) return "Not started";
  const date = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getMonth() + 1}/${date.getDate()} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
