import type { ResultRow } from "bip-native";
import { profile, type GuestExtension, type PlatformCapabilities } from "../../src/state/profile";

export type MockProfile = {
  files: boolean;
  sites: Record<string, string>;
  currency: string;
  bindings: string[];
  sources: Record<string, string>;
  values: Record<string, unknown>;
  capabilities?: Partial<PlatformCapabilities>;
  shortcutError?: string;
  hotkeyConflicts?: { action: string; chord: string; reason: string }[];
  needsAccessibility?: boolean;
  mediaKeyError?: string;
  switcherError?: string;
  screenAccess?: boolean;
  audioAccess?: boolean;
  reduceTransparency?: boolean;
  warning?: string;
  headphones?: { enabled: boolean; pending: boolean; warning?: string };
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

export const WINDOWS_CAPABILITIES: PlatformCapabilities = {
  os: "windows",
  configDisplayDir: "%APPDATA%\\bip",
  fileManagerName: "Explorer",
  trashName: "Recycle Bin",
  settingsAppName: "Windows Settings",
  modifierStyle: "windows",
  audioMaxVolume: 100,
  supportsSwitcher: false,
  supportsIsland: false,
  supportsPermissionsPane: false,
  supportsAccessibilityPrompt: false,
  supportsScreenRecordingPrompt: false,
  supportsAudioRecordingPrompt: false,
  supportsPasteboardPermission: false,
  supportsQuickLook: false,
  supportsPackageContents: false,
  supportsHaptics: false,
  supportsLidSetup: false,
  supportsThermalGuard: false,
  supportsTranslation: false,
};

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

export function mockAudioEmpty(action: string) {
  return action === "adjusted"
    ? false
    : {
        outputs: [],
        selected: null,
        volume: 50,
        muted: false,
        can_set_volume: true,
        can_mute: true,
        apps: [],
        warning: null,
      };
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

export const AI_USAGE_EXT_FIXTURE: GuestExtension = {
  name: "ai-usage",
  title: "AI Usage",
  version: "1.0.0",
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
  settings: [
    {
      key: "limit_warning",
      title: "Low Quota Warning",
      kind: "choice",
      options: ["10", "20", "30"],
      defaultValue: "20",
      value: "20",
      hasSecret: false,
    },
    {
      key: "claude_api_key",
      title: "Claude API Key",
      kind: "secret",
      options: [],
      defaultValue: null,
      value: null,
      placeholder: "sk-ant-…",
      hasSecret: true,
    },
  ],
  permissions: [],
  error: null,
  running: true,
  activeViews: 1,
  lastUsedMs: null,
  calls: 12,
  heapLimitMb: 256,
  logs: ["[ai-usage] refreshed"],
};

export const AMP_EXT_FIXTURE: GuestExtension = {
  name: "amp",
  title: "Amp",
  version: "1.0.0",
  bundled: true,
  installed: true,
  source: "bundled",
  canUpdate: false,
  enabled: true,
  approved: true,
  commands: [{ id: "ext:amp/show", title: "Amp Threads", action: false }],
  search: false,
  background: [15],
  launcher: ["amp/threads"],
  island: ["amp/threads"],
  widgets: [
    {
      id: "amp/threads",
      title: "Amp Threads",
      surfaces: ["launcher", "island"],
      launcherSpan: 6,
      islandSize: "half",
    },
  ],
  settings: [],
  permissions: [],
  error: null,
  running: true,
  activeViews: 0,
  lastUsedMs: null,
  calls: 0,
  heapLimitMb: 256,
  logs: [],
};

export function withProfile<T>(overrides: Partial<MockProfile>, fn: () => T): T {
  const prev = profile();
  profile.set(makeProfile(overrides) as ReturnType<typeof profile>);
  try {
    return fn();
  } finally {
    profile.set(prev);
  }
}
