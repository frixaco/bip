import { open } from "nsh/test";
import type { ResultRow } from "bip-native";

export type MockProfile = {
  files: boolean;
  sites: Record<string, string>;
  currency: string;
  bindings: string[];
  sources: Record<string, string>;
  values: Record<string, unknown>;
  capabilities?: Record<string, unknown>;
  shortcutError?: string;
  hotkeyConflicts?: { action: string; chord: string; reason: string }[];
  needsAccessibility?: boolean;
  screenAccess?: boolean;
  audioAccess?: boolean;
};

export function makeProfile(overrides: Partial<MockProfile> = {}): MockProfile {
  return {
    files: false,
    sites: {},
    currency: "USD",
    bindings: [],
    sources: {},
    values: {},
    ...overrides,
  };
}

export const SAFARI_ROW: ResultRow = {
  id: "com.apple.Safari",
  label: "Safari",
  kind: "Application",
  group: "Suggestions",
  actions: ["open", "reveal", "contents", "bundle", "path", "assign", "uninstall"],
  target: "/Applications/Safari.app",
};

export const SEARCH_EMOJI_ROW: ResultRow = {
  id: "emoji",
  label: "Search Emoji",
  kind: "Command",
  group: "Suggestions",
  actions: ["view", "assign"],
  target: "",
};

export const SAMPLE_APPS: readonly ResultRow[] = [
  SAFARI_ROW,
  {
    id: "com.apple.systempreferences",
    label: "System Settings",
    kind: "System Settings",
    group: "Suggestions",
    actions: ["open", "reveal", "bundle", "path", "assign"],
    target: "/System/Applications/System Settings.app",
  },
  {
    id: "files.search",
    label: "Search Files",
    kind: "Command",
    group: "Suggestions",
    actions: ["view", "assign"],
    target: "",
  },
  SEARCH_EMOJI_ROW,
];

export function mockClipboardOff(action: string) {
  return action === "status"
    ? { enabled: false, consented: false, always_allowed: false, running: false, warning: null, bytes: 0 }
    : [];
}

export function mockPowerOff() {
  return {
    active: false,
    paused: false,
    source: "",
    remaining: null as number | null,
    label: "Off",
    lid: false,
    lidReady: false,
    withheld: false,
    accessibility: true,
    warning: null as string | null,
  };
}

export const AI_USAGE_EXT_FIXTURE = {
  name: "ai-usage",
  title: "AI Usage",
  bundled: true,
  installed: true,
  source: "bundled",
  canUpdate: false,
  enabled: true,
  approved: true,
  commands: [{ id: "ext:ai-usage/show", title: "AI Usage", action: false }],
  search: false,
  background: [180],
  launcher: ["ai-usage/limits"],
  island: ["ai-usage/limits"],
  widgets: [
    {
      id: "ai-usage/limits",
      title: "AI Limits",
      surfaces: ["launcher", "island"],
      launcherSpan: 8,
      islandSize: "half",
    },
  ],
  settings: [],
  permissions: [],
  error: null,
  running: true,
  activeViews: 1,
  lastUsedMs: null,
  calls: 1,
  heapLimitMb: 256,
  logs: [] as string[],
};

export type OpenAppOptions = Parameters<typeof open>[1] & {
  bipNative?: Record<string, unknown>;
};

export function openApp(options: OpenAppOptions = {}) {
  const { bipNative, modules, ...rest } = options;
  const existingNative = (modules?.["bip-native"] ?? {}) as Record<string, unknown>;
  return open("../App.tsx", {
    platform: "macos",
    ...rest,
    modules: {
      ...modules,
      "bip-native": {
        "Bip.start": makeProfile(),
        "Extensions.list": () => [],
        ...existingNative,
        ...(bipNative ?? {}),
      },
    },
  });
}
