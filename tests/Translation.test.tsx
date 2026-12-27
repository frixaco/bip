import { expect, open, test } from "nsh/test";

test("translation actions use only the current answer and skip calculator history", async () => {
  const writes: [string, boolean][] = [];
  const history: string[] = [];
  const requests: string[] = [];
  const app = await open("../App.tsx", {
    platform: "macos",
    modules: { "bip-native": {
      "Bip.start": { values: {}, bindings: [] },
      "Bip.request": ({ method, query }: { method: string; query: string }) => {
        if (method === "power.status") return null;
        expect(method).toBe("search");
        requests.push(query);
        expect(app.texts()).toContain("Translating…");
        expect(app.texts()).not.toContain("Actions");
        if (query === "hello in german") throw new Error("Unavailable");
        return [{ id: "translate", group: "Translate", kind: "English", label: "Now is now",
          target: "Now is now", actions: ["copy", "paste", "use"] }];
      },
      "Bip.remember": (query: string) => { history.push(query); },
      "Bip.write": (text: string, paste: boolean) => { writes.push([text, paste]); },
    } },
  });
  await app.waitFor("Suggestions");
  await app.paste("id:palette", { text: "hello in german" });
  await app.waitUntil(() => app.texts().some(t => t.includes("Unavailable")));
  expect(app.texts()).not.toContain("Actions");
  await app.clear("id:palette");
  await app.paste("id:palette", { text: "今は今 in engl" });
  await app.waitFor("Now is now");
  expect(app.shows("id:calc-recent")).toBe(false);
  await app.type("id:palette", "ish");
  await app.keyboard.press("mod+k");
  await app.waitFor("Paste Translation");
  await app.press("id:action-panel >> Copy Translation");
  expect(writes).toEqual([["Now is now", false]]);
  expect(history).toEqual([]);
  expect(requests).toEqual(["hello in german", "今は今 in engl"]);
});
