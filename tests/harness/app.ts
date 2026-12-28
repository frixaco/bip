import { open, type App, type OpenOptions } from "nsh/test";
import { FIXED_TIME } from "./clock";
import { makeProfile, mockAudioEmpty, mockClipboardOff, mockPowerOff } from "./fixtures";

type ModuleMockMap = Record<string, ((...args: any[]) => unknown) | {} | null>;

export type TestOpenOptions = Omit<OpenOptions, "clock"> & {
  bipNative?: ModuleMockMap;
  /**
   * When true, leaves pure Rust query methods (`Bip.search`, `Bip.emoji`,
   * `Bip.tones`, `Bip.calculationText`) wired to the real `bip-native` kernel
   * while still isolating startup, login, audio, updates, and the manual clock.
   */
  realKernel?: boolean;
  /** Override the initial fixed clock instant (defaults to FIXED_TIME). */
  clockTime?: number;
};

function defaultRequest(req: { method?: string }) {
  if (req?.method === "power.status") return mockPowerOff();
  if (req?.method === "power.display") return null;
  if (req?.method === "updates.status") return { mode: "off", checkDue: false };
  if (req?.method === "accessibility.status") return { granted: true, settingsFront: false };
  if (req?.method === "servers.list") return [];
  if (req?.method === "shelf.list") return [];
  if (req?.method === "island.list") return [];
  if (req?.method === "commands.list" || req?.method === "commands.targets") return [];
  return null;
}

/**
 * Open the full Bip application (`App.tsx`) for a feature test.
 * Always runs on a deterministic manual clock and isolates OS/background side effects.
 */
export function openApp(options: TestOpenOptions = {}): Promise<App> {
  const { bipNative, modules, realKernel, clockTime, ...rest } = options;
  const existingNative = (modules?.["bip-native"] ?? {}) as ModuleMockMap;
  const baseNative: ModuleMockMap = {
    "Bip.prepareLaunch": () => true,
    "Bip.attach": true,
    "Bip.onEvent": () => () => {},
    "Bip.start": makeProfile(),
    "Bip.theme": null,
    "Bip.login": () => "Unavailable",
    "Bip.audio": mockAudioEmpty,
    "Bip.clipboard": mockClipboardOff,
    "Bip.pointerLocation": null,
    "Bip.calculations": () => [],
    "Bip.request": defaultRequest,
    "Extensions.list": () => [],
    "Extensions.onLauncherEvent": () => () => {},
  };
  if (realKernel) {
    // Allow real Rust kernel initialization via Bip.attach + Bip.onEvent when needed,
    // while keeping login/audio/updates/extensions isolated and fast.
    delete baseNative["Bip.prepareLaunch"];
    delete baseNative["Bip.attach"];
    delete baseNative["Bip.onEvent"];
  }
  return open("../App.tsx", {
    platform: "macos",
    ...rest,
    clock: { time: clockTime ?? FIXED_TIME },
    modules: {
      ...modules,
      "bip-native": {
        ...baseNative,
        ...existingNative,
        ...(bipNative ?? {}),
      },
    },
  });
}

/**
 * Open an isolated component harness inside `tests/harness/`.
 * Always runs on a deterministic manual clock and never boots `App.tsx`.
 */
export function openHarness(harnessEntry: string, options: TestOpenOptions = {}): Promise<App> {
  const { bipNative, modules, realKernel: _ignored, clockTime, ...rest } = options;
  const existingNative = (modules?.["bip-native"] ?? {}) as ModuleMockMap;
  return open(harnessEntry, {
    platform: "macos",
    ...rest,
    clock: { time: clockTime ?? FIXED_TIME },
    modules: {
      ...modules,
      "bip-native": {
        "Bip.theme": null,
        "Bip.login": () => "Unavailable",
        "Bip.audio": mockAudioEmpty,
        "Bip.clipboard": mockClipboardOff,
        "Bip.request": defaultRequest,
        "Extensions.list": () => [],
        "Extensions.onLauncherEvent": () => () => {},
        ...existingNative,
        ...(bipNative ?? {}),
      },
    },
  });
}

/** Wait for a user-visible element matching `selector` to appear. */
export function find(app: App, selector: string): Promise<void> {
  return app.waitFor(selector);
}

/** Wait for a user-visible element matching `selector` to disappear. */
export function findGone(app: App, selector: string): Promise<void> {
  return app.waitFor(selector, { state: "gone" });
}

/** Advance the deterministic test clock by `ms` milliseconds, frame by frame. */
export function advance(app: App, ms: number): Promise<void> {
  if (!app.clock) throw new Error("Test app was opened without a manual clock");
  return app.clock.runFor(ms);
}

/** Jump the deterministic test clock forward by `ms` milliseconds at once. */
export function fastForward(app: App, ms: number): Promise<void> {
  if (!app.clock) throw new Error("Test app was opened without a manual clock");
  return app.clock.fastForward(ms);
}
