import { expect, open, test } from "nsh/test";

test("a missing rate is only an error after the download settles", async () => {
  const updating = "Updating exchange rates…";
  const pending: { texts: string[]; enabled: boolean }[] = [];
  let offline = true;
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      // Keep the headless hotkey warning out of the footer.
      "Bip.start": { values: {}, bindings: [] },
      // NSH awaits the mock during input, so inspect the pending row here.
      "Bip.rates": () => {
        pending.push({ texts: app.texts(), enabled: app.shows(updating) && app.enabled(updating) });
        if (offline) throw new Error("Offline");
        return null;
      },
    } },
  });
  await app.waitFor("Suggestions");
  // A failed request, a successful retry still missing the pair, then a refresh.
  for (const query of ["120 usd in eur", "100 eur in usd", "120 usd in eur"]) {
    const attempts = pending.length;
    // Submit one edit so the bare amount doesn't start a separate conversion.
    await app.paste("id:palette", { text: query });
    await app.waitUntil(() => pending.length > attempts && app.shows("Exchange rate unavailable"));
    expect(pending.length).toBe(attempts + 1);
    const { texts, enabled } = pending[attempts];
    expect(texts).toContain("Calculator");
    expect(texts).toContain(updating);
    expect(enabled).toBe(false);
    expect(texts).not.toContain("Exchange rate unavailable");
    expect(texts).not.toContain("Error");
    expect(texts).not.toContain("Actions");
    expect(texts.some(text => text.includes("Offline"))).toBe(false);
    expect(app.texts()).toContain("Error");
    expect(app.texts().some(text => text.includes("Offline"))).toBe(offline);
    expect(app.texts()).not.toContain(updating);
    await app.clear("id:palette");
    offline = !offline;
  }
  await app.type("id:palette", "1kg + 2m");
  await app.waitFor("Incompatible units");
  expect(app.texts()).toContain("Error");
  expect(app.texts()).not.toContain(updating);
  expect(app.texts().some(text => text.includes("Offline"))).toBe(false);
});
