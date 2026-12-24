import { expect, open, test } from "nsh/test";

test("both usage providers fit beside each other and ⌘2 opens Antigravity", async () => {
  const opened: string[] = [];
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { values: { launcher: { usage: true } }, bindings: [] },
      "Bip.widget": (source: string) => {
        if (source === "codex") return [{ name: "7d", used: 80, reset: 1893456000 }];
        if (source === "antigravity") return [
          { name: "5h", used: 0, reset: null }, { name: "7d", used: 100, reset: 1893542400 },
        ];
        throw new Error("No current player");
      },
      "Bip.provider": (name: string) => { opened.push(name); },
    } },
  });
  await app.waitFor("Suggestions");
  await app.waitFor("Not started");
  const weekly = app.layout("id:widget-codex-7d")!;
  const short = app.layout("id:widget-antigravity-5h")!;
  const long = app.layout("id:widget-antigravity-7d")!;
  expect(weekly.y).toBe(short.y);
  expect(short.y).toBe(long.y);
  expect(weekly.x + weekly.width <= short.x && short.x + short.width <= long.x).toBe(true);
  expect([weekly, short, long].some(item => item.clipped || item.hidden)).toBe(false);
  await app.keyboard.press("up");
  await app.keyboard.press("mod+k");
  await app.waitFor("Open Antigravity Usage");
  await app.keyboard.press("escape");
  await app.keyboard.press("mod+2");
  expect(opened).toEqual(["antigravity"]);
});
