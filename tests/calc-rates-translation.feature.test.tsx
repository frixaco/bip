import { describe, expect, test } from "nsh/test";
import { find, openApp } from "./harness/app";
import { makeProfile, mockPowerOff } from "./harness/fixtures";

const SEARCH_INPUT = "label:Search apps, files, or calculate…";

describe("Calculator, exchange rates, site search, and translation flows", () => {
  test("calculator card evaluates units, chains answers, swaps units, avoids ⌘K overlap with Recent, and copies equations", async () => {
    const writes: Array<[string, boolean]> = [];
    const remembered: Array<[string, string]> = [];
    let refreshedRates = 0;

    const app = await openApp({
      realKernel: true,
      bipNative: {
        "Bip.calculations": () => [
          {
            id: "calc.history:1",
            label: "15% tip on $8 = 9.20 USD",
            kind: "Calculation",
            group: "Recent",
            actions: ["copy", "paste", "use"],
            target: "9.20 USD",
          },
          {
            id: "calc.history:2",
            label: "2^32 = 4,294,967,296",
            kind: "Calculation",
            group: "Recent",
            actions: ["copy", "paste", "use"],
            target: "4,294,967,296",
          },
        ],
        "Bip.remember": (query: string, answer: string) => { remembered.push([query, answer]); },
        "Bip.write": (text: string, paste: boolean) => { writes.push([text, paste]); },
        "Bip.rates": () => { refreshedRates++; return null; },
      },
    });

    await find(app, "Suggestions");
    await app.type(SEARCH_INPUT, "10kg + 500g");
    await find(app, "10.5 kg");
    expect(app.shows("label:10kg + 500g equals 10.5 kg")).toBe(true);
    expect(app.texts()).not.toContain("Calculator");

    // Pressing Enter or submitting the search field copies the answer and records history
    await app.keyboard.press("enter");
    expect(writes).toEqual([["10.5 kg", false]]);
    expect(remembered).toEqual([["10kg + 500g", "10.5 kg"]]);
    expect(app.window("main").state()?.visible).toBe(false);

    await app.reopen();
    await find(app, "Suggestions");
    await app.type(SEARCH_INPUT, "10kg + 500g");
    await app.submit(SEARCH_INPUT);
    expect(writes).toEqual([["10.5 kg", false], ["10.5 kg", false]]);
    expect(remembered).toEqual([["10kg + 500g", "10.5 kg"], ["10kg + 500g", "10.5 kg"]]);
    writes.length = 0;
    remembered.length = 0;

    // Recent answers strip duplicate "= <answer>" suffix
    await app.reopen();
    await find(app, "Suggestions");
    await app.type(SEARCH_INPUT, "10kg + 500g");
    await find(app, "role:region[Recent calculations]");
    expect(app.texts()).toContain("15% tip on $8");
    expect(app.texts()).toContain("9.20 USD");
    expect(app.texts()).not.toContain("15% tip on $8 = 9.20 USD");

    // ⌘K popover stays clear of Recent answers
    await app.keyboard.press("mod+k");
    await find(app, "Copy Unformatted");
    expect(app.shows("label:Copy Answer icon")).toBe(true);
    expect(app.texts()).not.toContain("Swap Units");
    const recentBox = app.layout("role:region[Recent calculations]")!;
    const panelBox = app.layout("label:Actions")!;
    expect(recentBox.x + recentBox.width).toBeLessThanOrEqual(panelBox.x);

    // Refresh Rates & Calculator History actions
    await app.press("label:Actions >> Refresh Rates");
    expect(refreshedRates).toBe(1);

    await app.keyboard.press("mod+k");
    await app.press("label:Actions >> Calculator History");
    await find(app, "15% tip on $8 = 9.20 USD");
    await app.keyboard.press("escape");
    await find(app, "role:region[Recent calculations]");

    // Use Answer in Search -> unit conversion -> Swap Units
    await app.keyboard.press("mod+k");
    await app.press("label:Actions >> Use Answer in Search");
    await app.type(SEARCH_INPUT, " in g");
    await find(app, "10,500 g");
    await app.keyboard.press("mod+k");
    await app.press("label:Actions >> Swap Units");
    await find(app, "0.0105 kg");

    // Click recent item -> append -> Copy Equation
    await app.press("label:2^32 equals 4,294,967,296");
    await app.type(SEARCH_INPUT, " + 4");
    await find(app, "4,294,967,300");
    await app.keyboard.press("mod+k");
    await app.press("label:Actions >> Copy Equation");
    expect(writes).toEqual([["4,294,967,296 + 4 = 4,294,967,300", false]]);
    expect(remembered).toContainEqual(["4,294,967,296 + 4", "4,294,967,300"]);
    expect(app.window("main").state()?.visible).toBe(false);

    // Unknown query shows No results without Actions
    await app.reopen();
    await app.type(SEARCH_INPUT, "zzqvvzzqvv");
    await find(app, "No results");
    expect(app.shows("label:Actions")).toBe(false);
  });

  test("explicit site search and math errors replace previous actions cleanly", async () => {
    const app = await openApp({ realKernel: true });
    await find(app, "Suggestions");

    await app.type(SEARCH_INPUT, "gh liquid glass");
    await find(app, "GitHub: liquid glass");
    await app.keyboard.press("mod+k");
    await find(app, "Copy Link");
    expect(app.texts()).not.toContain("Copy Bundle ID");
    await app.keyboard.press("mod+k");

    await app.clear(SEARCH_INPUT);
    await app.type(SEARCH_INPUT, "1kg + 2m");
    await find(app, "Incompatible units");
    await app.keyboard.press("mod+k");
    expect(app.texts()).not.toContain("Copy Link");
    expect(app.shows("label:Actions")).toBe(false);
  });

  test("a missing exchange rate is only an error after the download settles", async () => {
    const updating = "Updating exchange rates…";
    const pending: Array<{ texts: string[]; enabled: boolean }> = [];
    let offline = true;

    const app = await openApp({
      realKernel: true,
      bipNative: {
        "Bip.start": makeProfile(),
        "Bip.rates": () => {
          pending.push({ texts: app.texts(), enabled: app.shows(updating) && app.enabled(updating) });
          if (offline) throw new Error("Offline");
          return null;
        },
      },
    });

    await find(app, "Suggestions");
    for (const query of ["120 usd in eur", "100 eur in usd", "120 usd in eur"]) {
      const attempts = pending.length;
      await app.paste(SEARCH_INPUT, { text: query });
      await find(app, "Exchange rate unavailable");
      expect(pending.length).toBe(attempts + 1);

      const { texts, enabled } = pending[attempts];
      expect(texts).toContain("Calculator");
      expect(texts).toContain(updating);
      expect(enabled).toBe(false);
      expect(texts).not.toContain("Exchange rate unavailable");
      expect(texts).not.toContain("Error");
      expect(texts.some(t => t.includes("Offline"))).toBe(false);

      expect(app.texts()).toContain("Error");
      expect(app.texts().some(t => t.includes("Offline"))).toBe(offline);
      expect(app.texts()).not.toContain(updating);
      await app.clear(SEARCH_INPUT);
      offline = !offline;
    }

    await app.type(SEARCH_INPUT, "1kg + 2m");
    await find(app, "Incompatible units");
    expect(app.texts()).toContain("Error");
    expect(app.texts()).not.toContain(updating);
    expect(app.texts().some(t => t.includes("Offline"))).toBe(false);
  });

  test("long translations wrap inside the palette", async () => {
    const sentence = "Pourriez-vous nous réserver une table pour deux près de la fenêtre ce vendredi soir, s’il vous plaît ?";
    const app = await openApp({
      bipNative: { "Bip.search": [{
        id: "translate", group: "Translate", kind: "French", label: sentence, target: sentence, actions: ["copy", "paste"],
      }] },
    });
    await find(app, SEARCH_INPUT);
    await app.type(SEARCH_INPUT, "A table by the window on Friday evening in french");
    await find(app, sentence);
    const answer = app.layout(`text:${sentence}`)!;
    expect(answer.x + answer.width).toBeLessThan(app.window("main").state()!.contentBounds.size.width);
    expect(answer.height).toBeGreaterThan(32);
  });

  test("translation actions use only the current answer and skip calculator history", async () => {
    const writes: Array<[string, boolean]> = [];
    const history: string[] = [];
    const requests: string[] = [];

    const app = await openApp({
      realKernel: true,
      bipNative: {
        "Bip.start": makeProfile(),
        "Bip.request": (req: { method: string; query?: string }) => {
          if (req.method === "power.status") return mockPowerOff();
          if (req.method === "updates.status") return { mode: "off", checkDue: false };
          expect(req.method).toBe("search");
          requests.push(req.query ?? "");
          expect(app.texts()).toContain("Translating…");
          expect(app.shows("label:Actions")).toBe(false);
          if (req.query === "hello in german") throw new Error("Unavailable");
          return [{
            id: "translate",
            group: "Translate",
            kind: "English",
            label: "Now is now",
            target: "Now is now",
            actions: ["copy", "paste", "use"],
          }];
        },
        "Bip.remember": (query: string) => { history.push(query); },
        "Bip.write": (text: string, paste: boolean) => { writes.push([text, paste]); },
      },
    });

    await find(app, "Suggestions");
    await app.paste(SEARCH_INPUT, { text: "hello in german" });
    await find(app, "Error: Unavailable");
    expect(app.shows("label:Actions")).toBe(false);

    await app.clear(SEARCH_INPUT);
    await app.paste(SEARCH_INPUT, { text: "今は今 in engl" });
    await find(app, "Now is now");
    expect(app.shows("role:region[Recent calculations]")).toBe(false);

    // Extending the language prefix reuses the same normalized request
    await app.type(SEARCH_INPUT, "ish");
    await app.submit(SEARCH_INPUT);
    expect(writes).toEqual([["Now is now", false]]);
    expect(requests).toEqual(["hello in german", "今は今 in engl"]);
    writes.length = 0;

    await app.reopen();
    await find(app, "Suggestions");
    await app.paste(SEARCH_INPUT, { text: "今は今 in english" });
    await find(app, "Now is now");
    await app.keyboard.press("mod+k");
    await find(app, "Paste Translation");
    await app.press("label:Actions >> Copy Translation");

    expect(writes).toEqual([["Now is now", false]]);
    expect(history).toEqual([]);
    expect(requests).toEqual(["hello in german", "今は今 in engl", "今は今 in english"]);
  });
});
