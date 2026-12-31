import { describe, expect, test } from "nsh/test";
import { find, findGone, openApp } from "./harness/app";
import { FIXED_NOW_SEC } from "./harness/clock";
import { SAFARI_ROW, makeProfile, mockAudioEmpty, mockPowerOff } from "./harness/fixtures";

const ALL_INPUT = "label:Search apps, files, or calculate…";
const FILES_INPUT = "label:Search files and folders…";
const CLIPBOARD_INPUT = "label:Search clipboard";
const SERVERS_INPUT = "label:Filter dev servers";

describe("Lenses, Files search, Servers, and Clipboard transition flows", () => {
  test("Clipboard and Files render Markdown while text files keep literal markup and binary files keep their fallback", async () => {
    const markdown = "# Release notes\n\nBring **two** documents to the review.\n\n- Check the copy\n- Verify the layout";
    const literal = "# Build settings\nport = 4199\nmode = \"preview\"";
    const paths = ["Notes.MD", "local.toml", "archive.zip"];
    const entries = paths.map((name, i) => ({
      id: i + 1, kind: "files", files: [`/Documents/${name}`], preview: "", name: "", image: null,
      has_png: false, missing: false, pinned: false, source: "com.apple.finder", copied_at: FIXED_NOW_SEC - 60,
    }));
    const app = await openApp({
      bipNative: {
        "Bip.start": makeProfile({ files: true, values: { files: { roots: ["/Documents"] }, clipboard: { enabled: true } } }),
        "Bip.search": [SAFARI_ROW],
        "Bip.clipboard": (action: string, id: number) => {
          if (action === "status") return { enabled: true, consented: true, always_allowed: true, running: true };
          if (action === "search") return [...entries, { ...entries[0], id: 4, files: [], kind: "text", preview: "## Checklist\n\n**Ready**" }];
          if (action === "file-preview") return id === 3 ? null : { text: id === 1 ? markdown : literal, truncated: false };
          return null;
        },
        "Bip.files": () => entries.map(({ files: [target] }, i) => ({
          id: `file:${target}`, label: paths[i], kind: "File", group: "Files", actions: ["open"], target,
        })),
        "Bip.preview": () => ({ kind: "md", size: 98, content: { text: markdown, truncated: false }, modified: "Today, 12:00" }),
      },
    });
    await find(app, "Suggestions");
    await app.press("role:tab[Clipboard]");
    await find(app, "text:Release notes");
    await app.press("local.toml");
    await find(app, `text:${literal}`);
    expect(app.texts()).not.toContain("Release notes");
    await app.press("archive.zip");
    expect(app.texts()).toContain("/Documents/archive.zip");
    await app.press("text:## Checklist **Ready**");
    await find(app, "text:Checklist");
    await app.press("role:tab[Files]");
    await find(app, "role:region[File preview] >> text:Release notes");
  });

  test("5-lens Tab/Shift+Tab cycle, drag regions, help popover, and Servers retry & force-stop confirmation", async () => {
    let failServers = true;
    let serverListCalls = 0;
    const serverOps: Array<{ method: string; id?: string; force?: boolean }> = [];

    const app = await openApp({
      bipNative: {
        "Bip.start": makeProfile({
          files: true,
          values: {
            launcher: { reopen_within: " 0s " },
            clipboard: { enabled: true },
            files: { roots: ["~/Documents"] },
          },
        }),
        "Bip.search": [SAFARI_ROW],
        "Bip.files": (_q: string, _b: boolean, hidden: boolean) => [
          { id: "file:/Users/demo/Documents/README.md", label: "README.md", kind: "Markdown", group: "Files", actions: ["open"], target: "/Users/demo/Documents/README.md" },
          ...(hidden ? [{ id: "file:/Users/demo/Documents/.gitignore", label: ".gitignore", kind: "File", group: "Files", actions: ["open"], target: "/Users/demo/Documents/.gitignore" }] : []),
        ],
        "Bip.preview": () => ({ kind: "md", size: 120, modified: "Today, 12:00" }),
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 0 }
            : [],
        "Bip.audio": mockAudioEmpty,
        "Bip.request": (req: { method: string; id?: string; force?: boolean }) => {
          if (req.method === "power.status") return mockPowerOff();
          if (req.method === "updates.status") return { mode: "off", checkDue: false };
          if (req.method === "servers.list") {
            serverListCalls++;
            if (failServers) throw new Error("lsof unavailable");
            return [
              { id: "srv-1", name: "vite-dev", pid: 1010, port: 5173, url: "http://localhost:5173" },
              { id: "srv-2", name: "api-server", pid: 2020, port: 8080, url: "http://localhost:8080" },
            ];
          }
          if (req.method === "servers.open" || req.method === "servers.stop") {
            serverOps.push(req);
            return null;
          }
          return null;
        },
      },
    });

    await find(app, "Suggestions");
    for (const tab of ["All", "Clipboard", "Mixer", "Files", "Servers"]) {
      expect(app.shows(`role:tab[${tab}]`)).toBe(true);
    }
    expect(app.layout("role:tablist[Palette lenses]")!.height).toBeGreaterThan(0);

    // Help popover open & close
    await app.press("label:Keyboard shortcuts");
    await find(app, "role:region[Keyboard Shortcuts]");
    await app.press("label:Close shortcuts");
    await findGone(app, "role:region[Keyboard Shortcuts]");

    // Forward Tab cycle across all 5 lenses
    await app.keyboard.press("tab");
    await find(app, CLIPBOARD_INPUT);
    await find(app, "No copies yet");
    const lenses = app.layout("role:tablist[Palette lenses]")!;
    const empty = app.layout("text:No copies yet")!;
    expect(Math.abs(empty.y + empty.height / 2 - (lenses.y + lenses.height + 476) / 2)).toBeLessThan(32);
    await app.keyboard.press("tab");
    await find(app, "role:region[Volume Mixer]");
    await app.keyboard.press("tab");
    await find(app, FILES_INPUT);
    await app.keyboard.press("tab");
    await find(app, "role:region[Dev servers]");

    // Servers error + retry + filter + refresh + Escape popover layering + Force Stop dialog
    await find(app, "Couldn’t check dev servers");
    failServers = false;
    await app.press("Try Again");
    await find(app, "text:localhost:5173");
    expect(app.texts()).toContain("localhost:8080");
    expect(app.texts()).not.toContain("•");

    const beforeRefresh = serverListCalls;
    await app.press("label:Refresh servers");
    expect(serverListCalls).toBeGreaterThan(beforeRefresh);
    await app.reopen();
    await app.keyboard.press("v");
    expect(app.value(SERVERS_INPUT)).toBe("v");
    await app.press("label:Clear search");

    // Help popover closes on Escape without leaving Servers
    await app.press("label:Keyboard shortcuts");
    await find(app, "role:region[Keyboard Shortcuts]");
    await app.keyboard.press("escape");
    await findGone(app, "role:region[Keyboard Shortcuts]");
    expect(app.shows("role:region[Dev servers]")).toBe(true);

    // Select second server -> ⌘K Force Stop cancel then confirm
    await app.keyboard.press("down");
    await app.keyboard.press("mod+k");
    await find(app, "Force Stop Server");
    await app.press("Force Stop Server");
    await find(app, "Force stop api-server?");
    await app.press("Cancel");
    await findGone(app, "Force stop api-server?");
    expect(serverOps).toEqual([]);

    await app.keyboard.press("mod+k");
    await app.press("Force Stop Server");
    await find(app, "Force stop api-server?");
    await app.press("Force Stop");
    expect(serverOps).toEqual([{ method: "servers.stop", id: "srv-2", force: true }]);

    await app.type(SERVERS_INPUT, "vite");
    await findGone(app, "text:localhost:8080");
    await app.keyboard.press("enter");
    expect(serverOps.slice(1)).toEqual([{ method: "servers.open", id: "srv-1" }]);
    expect(app.window("main").state()?.visible).toBe(false);
    await app.reopen();
    await find(app, "Suggestions");
    await app.press("role:tab[Servers]");
    await find(app, "text:localhost:8080");

    // Clicking another row's Stop icon must not stop the keyboard selection or force quit.
    await app.press("label:Stop api-server (8080)");
    expect(serverOps.slice(2)).toEqual([{ method: "servers.stop", id: "srv-2", force: false }]);

    // Tab wraps Servers -> All; Shift+Tab walks backward
    await app.keyboard.press("tab");
    await find(app, "Suggestions");
    await app.keyboard.press("shift+tab");
    await find(app, "role:region[Dev servers]");
    await app.keyboard.press("shift+tab");
    await find(app, FILES_INPUT);
    await app.keyboard.press("shift+tab");
    await find(app, "role:region[Volume Mixer]");
    await app.keyboard.press("shift+tab");
    await find(app, CLIPBOARD_INPUT);
  });

  test("File Search reversed split, scope filtering, dotfiles, Quick Look, Escape restore, and unconfigured roots", async () => {
    const performed: string[] = [];

    // 1. Root search dotfile toggle & Hide Hidden Files action
    const rootApp = await openApp({
      bipNative: {
        "Bip.start": makeProfile({
          files: true,
          values: { files: { roots: ["~/Documents", "~/Studio"] } },
        }),
        "Bip.search": [],
        "Bip.files": (q: string, _b: boolean, hidden: boolean) => {
          if (hidden && q.toLowerCase().includes("xylophora")) {
            return [{ id: "file:/Users/demo/Documents/.xylophora.md", label: ".xylophora.md", kind: "Markdown", group: "Files", actions: ["open", "hidden"], target: "/Users/demo/Documents/.xylophora.md" }];
          }
          return [];
        },
        "Bip.preview": () => ({ kind: "md", size: 0, modified: "Today, 04:00" }),
      },
    });
    await find(rootApp, ALL_INPUT);
    await rootApp.type(ALL_INPUT, "xylophora");
    await find(rootApp, "No results");
    await rootApp.keyboard.press("shift+mod+.");
    await find(rootApp, ".xylophora.md");
    await rootApp.keyboard.press("mod+k");
    await rootApp.press("Hide Hidden Files");
    await find(rootApp, "No results");

    // 2. Files lens, Search Files command, Escape restore, scope filter, dotfiles, Quick Look, duplicates
    const app = await openApp({
      bipNative: {
        "Bip.start": makeProfile({
          files: true,
          values: { files: { roots: ["~/Documents", "~/Studio", "/Volumes/Backup/Documents"] } },
        }),
        "Bip.search": [
          { id: "files.search", label: "Search Files", kind: "Command", group: "Suggestions", actions: ["view"], target: "" },
        ],
        "Bip.files": (q: string, browse: boolean, hidden: boolean) => {
          const all = [
            { id: "file:/Users/demo/Documents/DESIGN.md", label: "DESIGN.md", kind: "Markdown", group: "Files", actions: ["reveal", "open", "quick-look", "hidden"], target: "/Users/demo/Documents/DESIGN.md" },
            { id: "file:/Volumes/Backup/Documents/archive.zip", label: "archive.zip", kind: "ZIP", group: "Files", actions: ["reveal", "open", "quick-look", "hidden"], target: "/Volumes/Backup/Documents/archive.zip" },
            { id: "file:/Users/demo/Documents/Quartz.md", label: "Quartz.md", kind: "Markdown", group: "Files", actions: ["reveal", "open", "quick-look", "hidden"], target: "/Users/demo/Documents/Quartz.md" },
            { id: "file:/Users/demo/Studio/Quartz.md", label: "Quartz.md", kind: "Markdown", group: "Files", actions: ["reveal", "open", "quick-look", "hidden"], target: "/Users/demo/Studio/Quartz.md" },
            ...(hidden ? [
              { id: "file:/Users/demo/Documents/.env", label: ".env", kind: "File", group: "Files", actions: ["reveal", "open", "quick-look", "hidden"], target: "/Users/demo/Documents/.env" },
              { id: "file:/Users/demo/Documents/.xylophora.md", label: ".xylophora.md", kind: "Markdown", group: "Files", actions: ["reveal", "open", "quick-look", "hidden"], target: "/Users/demo/Documents/.xylophora.md" },
            ] : []),
          ];
          const term = q.trim().toLowerCase();
          return term ? all.filter(r => r.label.toLowerCase().includes(term)) : browse ? all.slice(0, hidden ? 5 : 2) : [];
        },
        "Bip.preview": (id: string) => {
          if (id.includes("DESIGN.md")) return { kind: "md", size: 68400, modified: "Today, 01:48" };
          if (id.includes("Documents/Quartz.md")) return { kind: "md", size: 1, modified: "Today, 02:00" };
          if (id.includes("Studio/Quartz.md")) return { kind: "md", size: 1500, modified: "Today, 03:00" };
          return { kind: "md", size: 0, modified: "Today, 04:00" };
        },
        "Bip.perform": (_id: string, _q: string, action: string) => {
          performed.push(action);
          return null;
        },
      },
    });

    await find(app, ALL_INPUT);

    // Enter Search Files via command, verify Escape clears Files query before restoring main query
    await app.type(ALL_INPUT, "search files");
    await find(app, "Search Files");
    await app.keyboard.press("enter");
    await find(app, FILES_INPUT);
    await app.type(FILES_INPUT, "blue");
    await app.keyboard.press("escape");
    expect(app.shows(FILES_INPUT)).toBe(true);
    await app.keyboard.press("escape");
    await find(app, "Search Files");
    await app.clear(ALL_INPUT);

    // 3. Files lens: reversed split geometry, Quick Look button, scope filter, hidden toggle, shortcuts
    await app.press("role:tab[Files]");
    await find(app, "role:region[File preview]");
    expect(app.texts()).toContain("DESIGN.md");
    expect(app.texts()).toContain("MD file");
    expect(app.texts()).toContain("Today, 01:48");
    expect(app.texts()).not.toContain("Size");
    expect(app.shows("label:File icon")).toBe(true);

    const previewBox = app.layout("role:region[File preview]")!;
    const paletteWidth = app.window("main").state()!.contentBounds.size.width;
    expect(previewBox.width).toBeGreaterThan(200);
    expect(previewBox.width).toBeLessThan(paletteWidth * 0.5);
    expect(previewBox.x).toBeGreaterThan(paletteWidth * 0.5);

    await app.press("label:Quick Look");
    expect(performed).toEqual(["quick-look"]);

    // Scope dropdown filters out /Volumes/Backup/Documents/archive.zip
    expect(app.texts()).toContain("archive.zip");
    await app.press("label:Search scope");
    await app.press("In: Documents >> nth=0");
    expect(app.texts()).toContain("DESIGN.md");
    expect(app.texts()).not.toContain("archive.zip");
    await app.press("label:Search scope");
    await app.press("In: All folders");
    expect(app.texts()).toContain("archive.zip");

    // Shift+Cmd+. toggles hidden files; Cmd+Y Quick Looks without hiding window; Cmd+Enter opens
    await app.keyboard.press("shift+mod+.");
    await find(app, ".env");
    expect(app.texts()).toContain("Hidden: On");
    await app.keyboard.press("shift+mod+.");
    await findGone(app, ".env");

    await app.keyboard.press("mod+y");
    expect(app.window("main").state()?.visible).toBe(true);
    await app.keyboard.press("mod+enter");
    expect(performed).toEqual(["quick-look", "quick-look", "open"]);
    expect(app.window("main").state()?.visible).toBe(false);
    await app.reopen();
    await find(app, ALL_INPUT);
    await app.press("role:tab[Files]");

    // Duplicate filename disambiguation + 0 bytes / 1 byte / 1.5 KB size formatting
    await app.type(FILES_INPUT, "quartz");
    await find(app, "1 byte");
    expect(app.texts()).toContain("Documents");
    expect(app.texts()).toContain("Studio");
    await app.keyboard.press("down");
    await find(app, "1.5 KB");

    await app.clear(FILES_INPUT);
    await app.type(FILES_INPUT, "xylophora");
    await find(app, "No matching files or folders");
    await app.press("label:Show hidden files");
    await find(app, "0 bytes");

    // 4. Unconfigured roots shows setup empty state without scope/hidden controls
    const unconfigured = await openApp({
      bipNative: { "Bip.start": makeProfile({ files: false, values: { files: { roots: [] } } }) },
    });
    await find(unconfigured, "Suggestions");
    await unconfigured.press("role:tab[Files]");
    await find(unconfigured, "Choose which folders to search");
    expect(unconfigured.shows("File Search Settings")).toBe(true);
    expect(unconfigured.shows("label:Search scope")).toBe(false);
    expect(unconfigured.shows("label:Show hidden files")).toBe(false);
  });

  test("search bar, leading icon, and lens strip keep consistent alignment across all 5 lens tabs", async () => {
    const app = await openApp({
      bipNative: {
        "Bip.start": makeProfile({ files: true, values: { files: { roots: ["~"] }, clipboard: { enabled: true } } }),
        "Bip.search": [SAFARI_ROW],
        "Bip.files": () => [{ id: "file:/Users/demo/a.md", label: "a.md", kind: "Markdown", group: "Files", actions: ["open"], target: "/Users/demo/a.md" }],
        "Bip.preview": () => ({ kind: "md", size: 10, modified: "Today, 12:00" }),
        "Bip.clipboard": (action: string) =>
          action === "status"
            ? { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 128 }
            : [{ id: 1, kind: "text", preview: "hello", image: null, files: [], name: "", has_png: false, missing: false, pinned: false, copied_at: FIXED_NOW_SEC - 60, source: "Rex" }],
      },
    });

    await find(app, "Suggestions");
    const allIcon = app.layout("label:Search icon")!;
    const allInput = app.layout(ALL_INPUT)!;
    const allLens = app.layout("role:tablist[Palette lenses]")!;
    expect(allIcon.x).toBeGreaterThan(0);
    expect(allIcon.x + allIcon.width).toBeLessThan(allInput.x);
    expect(allInput.height).toBeGreaterThan(30);
    expect(allLens.height).toBeGreaterThan(24);
    expect(allInput.y + allInput.height).toBeLessThanOrEqual(allLens.y);

    // Clipboard enabled
    await app.press("role:tab[Clipboard]");
    await find(app, "role:region[Clipboard preview]");
    expect(app.shows("label:Back")).toBe(false);
    expect(app.layout("label:Clipboard search icon")).toMatchObject({ x: allIcon.x, y: allIcon.y });
    expect(app.layout(CLIPBOARD_INPUT)).toMatchObject({ x: allInput.x, y: allInput.y, height: allInput.height });
    expect(app.layout("role:tablist[Palette lenses]")).toMatchObject({ x: allLens.x, y: allLens.y, height: allLens.height });
    expect(app.layout("role:region[Clipboard preview]")!.y).toBeGreaterThanOrEqual(allLens.y + allLens.height);

    // Mixer
    await app.press("role:tab[Mixer]");
    await find(app, "role:region[Master volume]");
    expect(app.shows("label:Back")).toBe(false);
    expect(app.layout("label:Volume Mixer icon")).toMatchObject({ x: allIcon.x, y: allIcon.y });
    expect(app.layout("role:header[Volume Mixer]")!.x).toBe(allInput.x);
    expect(app.layout("role:tablist[Palette lenses]")).toMatchObject({ x: allLens.x, y: allLens.y, height: allLens.height });
    expect(app.layout("role:region[Master volume]")!.y).toBeGreaterThanOrEqual(allLens.y + allLens.height);

    // Files
    await app.press("role:tab[Files]");
    await find(app, "role:region[File preview]");
    expect(app.shows("label:Back")).toBe(false);
    expect(app.layout("label:Files search icon")).toMatchObject({ x: allIcon.x, y: allIcon.y });
    expect(app.layout(FILES_INPUT)).toMatchObject({ x: allInput.x, y: allInput.y, height: allInput.height });
    expect(app.layout("role:tablist[Palette lenses]")).toMatchObject({ x: allLens.x, y: allLens.y, height: allLens.height });
    expect(app.layout("role:region[File preview]")!.y).toBeGreaterThanOrEqual(allLens.y + allLens.height);

    // Servers
    await app.press("role:tab[Servers]");
    await find(app, SERVERS_INPUT);
    expect(app.layout("label:Dev servers icon")).toMatchObject({ x: allIcon.x, y: allIcon.y });
    expect(app.layout(SERVERS_INPUT)).toMatchObject({ x: allInput.x, y: allInput.y, height: allInput.height });
    expect(app.layout("role:tablist[Palette lenses]")).toMatchObject({ x: allLens.x, y: allLens.y, height: allLens.height });

    // Clipboard setup (disabled)
    const setupApp = await openApp({ bipNative: { "Bip.search": [SAFARI_ROW] } });
    await find(setupApp, "Suggestions");
    await setupApp.press("role:tab[Clipboard]");
    await find(setupApp, "role:region[Clipboard setup]");
    expect(setupApp.shows("label:Back")).toBe(false);
    expect(setupApp.layout("label:Clipboard setup icon")).toMatchObject({ x: allIcon.x, y: allIcon.y });
    expect(setupApp.layout("role:tablist[Palette lenses]")).toMatchObject({ x: allLens.x, y: allLens.y, height: allLens.height });
  });

  test("Clipboard Enter hides before paste, while Paste and Keep Open stays visible", async () => {
    const visibleAtPaste: boolean[] = [];
    const app = await openApp({
      bipNative: {
        "Bip.search": [SAFARI_ROW],
        "Bip.clipboard": (action: string) => {
          if (action === "status") return { enabled: true, consented: true, always_allowed: true, running: true };
          if (action === "search") return [{
            id: 1, kind: "text", preview: "Draft note", image: null, files: [], name: "", has_png: false,
            missing: false, pinned: false, copied_at: FIXED_NOW_SEC - 30, source: "Rex",
          }];
          if (action === "paste") visibleAtPaste.push(app.window("main").state()!.visible);
          return "";
        },
      },
    });
    await find(app, "Suggestions");
    await app.press("role:tab[Clipboard]");
    await find(app, "Draft note");
    await app.keyboard.press("alt+enter");
    expect(app.window("main").state()?.visible).toBe(true);
    await app.keyboard.press("enter");
    expect(visibleAtPaste).toEqual([true, false]);
    expect(app.window("main").state()?.visible).toBe(false);
    await app.reopen();
    await find(app, ALL_INPUT);
  });

  test("switching between All and Clipboard lenses with async status avoids flashing setup copy", async () => {
    const snapshotsDuringStatus: Array<{ texts: string[]; setupShown: boolean }> = [];
    const statusValue = { enabled: true, consented: true, always_allowed: true, running: true, warning: null, bytes: 128 };
    const entries = [{
      id: 1, kind: "text", preview: "Cached clipboard note", image: null, files: [],
      name: "", has_png: false, missing: false, pinned: false, copied_at: FIXED_NOW_SEC - 30, source: "Rex",
    }];

    const app = await openApp({
      bipNative: {
        "Bip.search": [SAFARI_ROW],
        "Bip.clipboard": (action: string) => {
          if (action === "status") {
            snapshotsDuringStatus.push({
              texts: app.texts(),
              setupShown: app.shows("role:region[Clipboard setup]"),
            });
            return statusValue;
          }
          if (action === "search") return entries;
          return null;
        },
      },
    });

    await find(app, "Suggestions");
    await app.press("role:tab[Clipboard]");
    await find(app, "Cached clipboard note");
    expect(snapshotsDuringStatus.length).toBe(1);
    expect(snapshotsDuringStatus[0].texts).toContain("Search clipboard…");
    expect(snapshotsDuringStatus[0].texts).not.toContain("Clipboard History");
    expect(snapshotsDuringStatus[0].texts).not.toContain("Checking access…");

    // Returning to Clipboard while a fresh status check runs shows cached entries without flashing setup
    await app.press("role:tab[All]");
    await find(app, "Suggestions");
    await app.press("role:tab[Clipboard]");
    await find(app, "Cached clipboard note");
    expect(snapshotsDuringStatus.length).toBe(2);
    expect(snapshotsDuringStatus[1].setupShown).toBe(false);
    expect(snapshotsDuringStatus[1].texts).toContain("Cached clipboard note");
    expect(snapshotsDuringStatus[1].texts).not.toContain("Clipboard History");
  });
});
