import { expect, open, test } from "nsh/test";

test("both usage providers show remaining rings beside each other and ⌘2 opens Antigravity", async () => {
  const opened: string[] = [];
  let used = 4;
  const app = await open("../App.tsx", {
    platform: "macos",
    clock: {},
    modules: { "bip-native": {
      "Bip.start": { values: { launcher: { usage: true } }, bindings: [] },
      "Bip.widget": (source: string) => {
        if (source === "codex") return [{ name: "7d", used: 80, reset: 1893456000 }];
        if (source === "antigravity") return [
          { name: "5h", used: 0, reset: null }, { name: "7d", used, reset: 1893542400 },
        ];
        throw new Error("No current player");
      },
      "Bip.provider": (name: string) => { opened.push(name); },
    } },
  });
  await app.waitFor("Suggestions");
  await app.waitFor("Not started");
  expect(app.shows("id:widget-codex-ring")).toBe(true);
  expect(app.shows("id:widget-antigravity-ring")).toBe(true);
  expect(app.texts()).toContain("7d 20%");
  expect(app.texts()).toContain("7d 96%");
  expect(app.texts()).not.toContain("7d 4%");
  for (const [nextUsed, expectedLeft, previousLeft] of [[5, 95, 96], [100, 0, 95]] as const) {
    used = nextUsed;
    await app.clock!.fastForward(180000);
    await app.waitFor(`7d ${expectedLeft}%`);
    expect(app.texts()).not.toContain(`7d ${previousLeft}%`);
    expect(app.texts()).toContain("7d 20%");
  }
  const weekly = app.layout("id:widget-codex-7d")!;
  const short = app.layout("id:widget-antigravity-5h")!;
  const long = app.layout("id:widget-antigravity-7d")!;
  expect(weekly.y).toBe(short.y);
  expect(short.y).toBe(long.y);
  expect(weekly.x + weekly.width <= short.x && short.x + short.width <= long.x).toBe(true);
  expect([weekly, short, long].some(item => item.clipped || item.hidden)).toBe(false);
  await app.hover("id:widget-antigravity-7d");
  await app.clock!.runFor(1200);
  expect(app.texts().some(t => t.startsWith("Resets "))).toBe(true);
  await app.keyboard.press("up");
  await app.keyboard.press("mod+k");
  await app.waitFor("Open Antigravity Usage");
  await app.keyboard.press("escape");
  await app.keyboard.press("mod+2");
  expect(opened).toEqual(["antigravity"]);
});

test("AI limits rings floor 0.4% used to 99%, never round up, and have zero decorative dots", async () => {
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: {
      "bip-native": {
        "Bip.start": { values: { launcher: { usage: true } }, bindings: [] },
        "Bip.widget": (source: string) => {
          if (source === "codex") return [{ name: "5h", used: 85, reset: 1893456000 }];
          if (source === "antigravity") return [{ name: "5h", used: 0.4, reset: 1893542400 }];
          throw new Error("No current player");
        },
      },
    },
  });
  await app.waitFor("Suggestions");
  await app.waitFor("5h 99.6%");
  const texts = app.texts();
  expect(texts).toContain("15%");
  expect(texts).toContain("99%");
  expect(texts).not.toContain("100%");
  expect(texts.includes("•")).toBe(false);
  expect(texts.includes("○")).toBe(false);
  const codexRing = app.layout("id:widget-codex-ring")!;
  const agyRing = app.layout("id:widget-antigravity-ring")!;
  expect(codexRing.clipped || agyRing.clipped).toBe(false);
  expect(codexRing.x + codexRing.width < agyRing.x).toBe(true);
});

test("AI limits hydrate immediately from Storage cache without Checking flash and persist across reveals", async () => {
  let resolveSlow!: (rows: { name: string; used: number; reset: number | null }[]) => void;
  const slowCodex = new Promise<{ name: string; used: number; reset: number | null }[]>(r => {
    resolveSlow = r;
  });

  const app = await open("../App.tsx", {
    platform: "macos",
    storage: {
      "bip.limits.cache.codex": JSON.stringify({
        value: [{ name: "5h", used: 35, reset: 1893456000 }],
        fetchedAt: Date.now() - 120_000,
      }),
      "bip.limits.cache.antigravity": JSON.stringify({
        value: [{ name: "5h", used: 10, reset: 1893542400 }],
        fetchedAt: Date.now() - 10_000,
      }),
    },
    modules: {
      "bip-native": {
        "Bip.start": { values: { launcher: { usage: true } }, bindings: [] },
        "Bip.widget": (source: string) => {
          if (source === "codex") return slowCodex;
          if (source === "antigravity") return [{ name: "5h", used: 10, reset: 1893542400 }];
          throw new Error("No current player");
        },
      },
    },
  });

  // Hydrated values render immediately even before slowCodex resolves
  await app.waitFor("5h 65%");
  expect(app.texts()).toContain("5h 90%");
  expect(app.texts()).not.toContain("Checking…");

  // Once the background refresh completes, the UI updates seamlessly and persists to Storage
  resolveSlow([{ name: "5h", used: 42, reset: 1893456000 }]);
  await app.waitFor("5h 58%");
  const saved = JSON.parse(app.storage()["bip.limits.cache.codex"] ?? "{}");
  expect(saved.value?.[0]?.used).toBe(42);
});
