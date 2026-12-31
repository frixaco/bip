import { Text, View, computed, effect, linkedSignal, openUrl, resource, signal } from "nsh";
import { Button, Input } from "nsh/base";
import { Bip } from "bip-native";
import { formatChordParts, normalizeChord } from "../state/chords";
import { hotkeyConflicts } from "../state/hotkeys";
import { assignment, capabilities, message, profile, refresh, save } from "../state/profile";
import { ChordRecorder, clearRecording } from "../ui/ChordRecorder";
import { Control, DialogBox, Dropdown, IconButton } from "../ui/Controls";
import { Icon, type IconName } from "../ui/Icons";
import { cardSurface, inputBase } from "../ui/tokens";
import { CommandEditor, resolveCommandIcon, type ScriptCommand } from "./CommandEditor";

const values = () => profile()?.values;

const COMMAND_PRESETS = [
  { value: "bip.toggle", label: "Open Bip Launcher (bip.toggle)" },
  { value: "clipboard.history", label: "Clipboard History (clipboard.history)" },
  { value: "files.search", label: "Search Files (files.search)" },
  { value: "mixer", label: "Volume Mixer (mixer)" },
  { value: "keep-awake.toggle", label: "Toggle Keep Awake (keep-awake.toggle)" },
  { value: "cleaning.start", label: "Start Cleaning Mode (cleaning.start)" },
];

export async function openKeyboardSettings() {
  try {
    const direct = await Promise.resolve(Bip.find("com.apple.Keyboard-Settings.extension"));
    const pane = direct?.id
      ? direct
      : (await Promise.resolve(Bip.search("Keyboard")))?.find(
          row =>
            row.kind === "System Settings"
            && (row.target.toLowerCase().includes("keyboard") || row.label.toLowerCase().includes("keyboard")),
        );
    if (pane?.id) {
      await Bip.perform(pane.id, "", "open", false, false, []);
      return;
    }
  } catch {
    // Fall through to system URL fallback below.
  }
  try {
    await Bip.provider("keyboard");
  } catch {
    try {
      await openUrl("x-apple.systempreferences:com.apple.Keyboard-Settings.extension");
    } catch {
      message.set(`Open ${capabilities().settingsAppName} → Keyboard to adjust system shortcuts.`);
    }
  }
}

export function ToggleOnboarding() {
  const hasToggle = () => Object.values(values()?.hotkeys ?? {}).includes("bip.toggle");
  const saving = signal(false);
  const macStyle = () => capabilities().modifierStyle === "mac";
  const suggestedChord = () => (macStyle() ? "cmd+space" : "alt+space");
  const suggestedLabel = () => (macStyle() ? "Use ⌘Space" : "Use Alt+Space");

  async function bindToggle(chord: string) {
    if (saving() || !chord) return;
    saving.set(true);
    await save("hotkeys", chord, "bip.toggle");
    saving.set(false);
  }

  return (
    <If when={!hasToggle()}>
      <View testID="toggle-onboarding" class={`${cardSurface} px-4 py-3 gap-2`}>
        <View class="flex-row items-start gap-3">
          <Icon name="keyboard" size={16} tone="secondary" />
          <View class="flex-1 gap-0.5">
            <Text class="text-[13px] font-medium text-foreground">Open Bip</Text>
            <Text class="text-[12px] text-muted-foreground">
              {macStyle()
                ? "To open Bip with ⌘Space, turn off Spotlight’s shortcut first."
                : "Choose a shortcut to open Bip from any app."}
            </Text>
          </View>
        </View>
        <View class="flex-row flex-wrap items-center gap-2 pl-7">
          <Button
            testID="onboarding-use-cmd-space"
            accessibilityLabel={suggestedLabel()}
            disabled={saving()}
            onPress={() => void bindToggle(suggestedChord())}
            class="h-7 px-2.5 rounded-[8px] border border-border bg-secondary hover:bg-accent active:bg-muted focus-visible:border-ring flex-row items-center disabled:opacity-50"
          >
            <Text class="text-[12px] font-medium text-foreground">{suggestedLabel()}</Text>
          </Button>
          <ChordRecorder
            id="onboarding-record"
            value=""
            idleLabel="Record Custom…"
            onRecord={chord => void bindToggle(chord)}
          />
          <If when={macStyle()}>
            <Button
              testID="onboarding-keyboard-settings"
              accessibilityLabel="Open Keyboard Shortcuts"
              onPress={() => void openKeyboardSettings()}
              class="h-7 px-2 rounded-[8px] hover:bg-secondary active:bg-accent focus-visible:bg-accent flex-row items-center gap-1"
            >
              <Text class="text-[12px] text-secondary-foreground">Keyboard Shortcuts</Text>
              <Icon name="external-link" size={12} tone="secondary" />
            </Button>
          </If>
        </View>
      </View>
    </If>
  );
}

type BindableTarget = {
  id: string;
  label: string;
  kind: string;
  icon?: string | null;
};

type UnifiedRow = {
  key: string;
  targetId: string;
  title: string;
  subtitle: string;
  icon: IconName;
  accent: boolean;
  chord: string;
  alias: string;
  script?: ScriptCommand;
};

export const commandEditorTarget = signal<ScriptCommand | "new" | null>(null);
export const shortcutPickerOpen = signal(false);

export function resetHotkeysView() {
  commandEditorTarget.set(null);
  shortcutPickerOpen.set(false);
}

export function HotkeysHeaderActions() {
  return (
    <If when={commandEditorTarget() === null}>
      <View class="flex-row items-center gap-1.5">
        <Button
          testID="hotkeys-new-shortcut"
          accessibilityLabel="New Shortcut"
          selected={shortcutPickerOpen()}
          onPress={() => shortcutPickerOpen.update(v => !v)}
          class={`h-7 px-2.5 rounded-[8px] border border-border hover:bg-accent active:bg-muted focus-visible:border-ring flex-row items-center gap-1 ${shortcutPickerOpen() ? "bg-accent" : "bg-secondary"}`}
        >
          <Icon name="plus" size={12} tone="secondary" />
          <Text class="text-[12px] font-medium text-foreground">Shortcut</Text>
        </Button>
        <Button
          testID="hotkeys-new-command"
          accessibilityLabel="New Command"
          onPress={() => {
            clearRecording();
            shortcutPickerOpen.set(false);
            commandEditorTarget.set("new");
          }}
          class="h-7 px-2.5 rounded-[8px] bg-secondary border border-border hover:bg-accent active:bg-muted focus-visible:border-ring flex-row items-center gap-1"
        >
          <Icon name="plus" size={12} tone="secondary" />
          <Text class="text-[12px] font-medium text-foreground">Command</Text>
        </Button>
      </View>
    </If>
  );
}

function friendlyTargetMeta(
  targetId: string,
  targets: readonly BindableTarget[],
  scripts: readonly ScriptCommand[],
): { title: string; subtitle: string; icon: IconName; accent: boolean } {
  const script = scripts.find(s => s.id === targetId);
  if (script) {
    return {
      title: script.title,
      subtitle: "Shell command",
      icon: resolveCommandIcon(script.icon),
      accent: false,
    };
  }
  const found = targets.find(t => t.id === targetId);
  if (found) {
    return {
      title: found.label,
      subtitle: found.kind === "Application" ? "App" : found.kind,
      icon: found.kind === "Application"
        ? "grid"
        : found.id === "bip.toggle"
          ? "search"
          : found.kind === "Extension"
            ? "puzzle"
            : "sliders",
      accent: found.id === "bip.toggle",
    };
  }
  const preset = COMMAND_PRESETS.find(c => c.value === targetId);
  if (preset) {
    return {
      title: preset.label.replace(/\s*\([^)]+\)\s*$/, ""),
      subtitle: "Command",
      icon: targetId === "bip.toggle" ? "search" : "sliders",
      accent: targetId === "bip.toggle",
    };
  }
  if (targetId.startsWith("app:")) {
    const bundle = targetId.slice(4);
    const catalogRow = Bip.find(bundle);
    return {
      title: catalogRow?.label || bundle.split(".").at(-1) || bundle,
      subtitle: "App",
      icon: "grid",
      accent: false,
    };
  }
  const catalogRow = Bip.find(targetId);
  return {
    title: catalogRow?.label || targetId,
    subtitle: catalogRow?.kind || "Command",
    icon: targetId.startsWith("cmd:") ? "terminal" : "sliders",
    accent: false,
  };
}

function InlineAliasInput(p: { targetId: string; title: string; value: string; disabled?: boolean }) {
  const draft = linkedSignal(() => p.value);
  function commit() {
    const next = draft().trim();
    if (next === p.value.trim()) return;
    void save("aliases", p.targetId, next || null);
  }
  return (
    <Input
      testID={`alias-inline-${p.targetId}`}
      accessibilityLabel={`Alias for ${p.title}`}
      placeholder="Alias"
      value={draft()}
      disabled={p.disabled}
      onChange={e => draft.set(e.value)}
      onSubmit={commit}
      onBlur={commit}
      class={`w-[104px] ${inputBase}`}
    />
  );
}

export function HotkeysPane() {
  const refreshTick = signal(0);

  const scriptsRes = resource(
    () => [profile(), refreshTick()] as const,
    async () => {
      const res = await Bip.request({ method: "commands.list" });
      return Array.isArray(res) ? (res as ScriptCommand[]) : [];
    },
  );

  const targetsRes = resource(
    () => [profile(), refreshTick()] as const,
    async () => {
      const res = await Bip.request({ method: "commands.targets" });
      return Array.isArray(res) ? (res as BindableTarget[]) : [];
    },
  );

  const scripts = () => (scriptsRes.error() ? [] : (scriptsRes() ?? []));
  const targets = () => (targetsRes.error() ? [] : (targetsRes() ?? []));
  const loadError = () => {
    const err = scriptsRes.error() ?? targetsRes.error();
    return err ? String(err).replace(/^(Error: )+/, "") : "";
  };

  const pickerTarget = signal("bip.toggle");
  const pickerChord = signal("");
  const pickerError = signal("");
  const saving = signal(false);
  const deletingScript = signal<ScriptCommand | null>(null);

  effect(() => {
    const current = assignment();
    if (!current) return;
    pickerTarget.set(current.kind === "Application" ? `app:${current.id}` : current.id);
    shortcutPickerOpen.set(true);
  });

  const hotkeysMap = computed(() => values()?.hotkeys ?? {});
  const aliasesMap = computed(() => values()?.aliases ?? {});
  const conflicts = () => hotkeyConflicts(profile());

  const pickerOptions = computed(() => {
    const list = targets();
    if (list.length > 0) {
      const counts = new Map<string, number>();
      for (const t of list) counts.set(t.label, (counts.get(t.label) ?? 0) + 1);
      return list.map(t => ({
        value: t.id,
        label: counts.get(t.label) === 1 ? t.label : `${t.label} (${t.kind})`,
      }));
    }
    return COMMAND_PRESETS.map(p => ({
      value: p.value,
      label: p.label.replace(/\s*\([^)]+\)\s*$/, ""),
    }));
  });

  const rows = computed<UnifiedRow[]>(() => {
    const out: UnifiedRow[] = [];
    const seenTargets = new Set<string>();
    const hotkeys = hotkeysMap();
    const aliases = aliasesMap();
    const scriptList = scripts();
    const targetList = targets();

    const chordForTarget = (targetId: string) =>
      Object.entries(hotkeys).find(([, v]) => v === targetId)?.[0] ?? "";

    // 1. Custom shell commands first (always visible even before assigning a hotkey).
    for (const sc of scriptList) {
      seenTargets.add(sc.id);
      out.push({
        key: `script:${sc.slug}`,
        targetId: sc.id,
        title: sc.title,
        subtitle: "Shell command",
        icon: resolveCommandIcon(sc.icon),
        accent: false,
        chord: chordForTarget(sc.id),
        alias: aliases[sc.id] ?? "",
        script: sc,
      });
    }

    // 2. Every other bound global shortcut (apps, built-in commands, extensions).
    for (const [chord, targetId] of Object.entries(hotkeys)) {
      if (!targetId || seenTargets.has(targetId)) continue;
      seenTargets.add(targetId);
      const meta = friendlyTargetMeta(targetId, targetList, scriptList);
      out.push({
        key: `hotkey:${chord}:${targetId}`,
        targetId,
        title: meta.title,
        subtitle: meta.subtitle,
        icon: meta.icon,
        accent: meta.accent,
        chord,
        alias: aliases[targetId] ?? "",
      });
    }

    return out;
  });

  function isChordTaken(candidate: string, ignoreTarget?: string) {
    const norm = normalizeChord(candidate);
    if (!norm) return false;
    return Object.entries(hotkeysMap()).some(([k, v]) => {
      if (!v) return false;
      if (ignoreTarget && v === ignoreTarget) return false;
      return normalizeChord(k) === norm;
    });
  }

  async function rebindRow(row: UnifiedRow, nextChord: string) {
    const norm = normalizeChord(nextChord);
    if (!norm) return;
    if (isChordTaken(norm, row.targetId)) {
      message.set(`Shortcut ${formatChordParts(norm).join(" ")} is already assigned.`);
      return;
    }
    saving.set(true);
    try {
      const prevKey = Object.entries(hotkeysMap()).find(([, v]) => v === row.targetId)?.[0];
      // Persist the new chord first; only delete the previous chord if saving succeeded.
      const ok = await save("hotkeys", norm, row.targetId);
      if (ok && prevKey && normalizeChord(prevKey) !== norm) {
        await save("hotkeys", prevKey, null);
      }
    } finally {
      saving.set(false);
    }
  }

  async function clearRowChord(row: UnifiedRow) {
    if (!row.chord) return;
    saving.set(true);
    try {
      await save("hotkeys", row.chord, null);
    } finally {
      saving.set(false);
    }
  }

  async function addQuickShortcut() {
    if (saving()) return;
    const norm = normalizeChord(pickerChord());
    const targetId = pickerTarget().trim();
    if (!targetId) {
      pickerError.set("Pick a command or app.");
      return;
    }
    if (!norm) {
      pickerError.set("Record a shortcut first.");
      return;
    }
    if (isChordTaken(norm)) {
      pickerError.set("That shortcut is already assigned.");
      return;
    }
    saving.set(true);
    pickerError.set("");
    try {
      const ok = await save("hotkeys", norm, targetId);
      if (ok) {
        pickerChord.set("");
        shortcutPickerOpen.set(false);
        assignment.set(undefined);
      } else {
        pickerError.set(message() || "Could not save shortcut.");
      }
    } finally {
      saving.set(false);
    }
  }

  async function confirmDeleteScript() {
    const sc = deletingScript();
    if (!sc || saving()) return;
    saving.set(true);
    try {
      await Bip.request({ method: "commands.delete", slug: sc.slug });
      deletingScript.set(null);
      await refresh("config");
      refreshTick.update(n => n + 1);
    } catch (e) {
      message.set(String(e).replace(/^(Error: )+/, ""));
      deletingScript.set(null);
    } finally {
      saving.set(false);
    }
  }

  const editingTarget = () => commandEditorTarget();

  return (
    <View testID="hotkeys-pane" class="gap-3.5">
      <If
        when={editingTarget() !== null}
        else={
          <>
            <ToggleOnboarding />

            <If when={loadError()}>
              <View testID="hotkeys-load-error" class={`${cardSurface} p-3 flex-row items-center gap-2 border-destructive`}>
                <Icon name="alert" size={14} tone="destructive" />
                <Text class="flex-1 text-[12px] text-destructive">
                  {`Couldn’t load custom commands: ${loadError()}`}
                </Text>
                <Control
                  id="hotkeys-retry-load"
                  label="Retry"
                  press={() => refreshTick.update(n => n + 1)}
                />
              </View>
            </If>

            <If when={conflicts().length > 0}>
              <View testID="hotkey-conflicts" role="alert" accessibilityLabel="Shortcut registration conflict" class={`${cardSurface} p-3.5 gap-1.5 border-destructive`}>
                <View class="flex-row items-center gap-2">
                  <Icon name="alert" size={14} tone="destructive" />
                  <Text class="text-[12px] font-medium text-destructive">Shortcut registration conflict</Text>
                </View>
                <Each of={conflicts()}>
                  {item => (
                    <Text class="text-[12px] text-secondary-foreground">
                      {item().chord ? `${item().chord}: ${item().reason}` : item().reason}
                    </Text>
                  )}
                </Each>
              </View>
            </If>

            {/* Quick Add App / Built-in Shortcut Bar */}
            <If when={shortcutPickerOpen()}>
              <View testID="shortcut-picker-bar" class={`${cardSurface} p-3 gap-2.5`}>
                <View class="flex-row items-center gap-2">
                  <View class="flex-1">
                    <Dropdown
                      id="shortcut-target-picker"
                      label="Choose app or command"
                      placeholder="Choose app or command…"
                      searchable
                      options={pickerOptions()}
                      value={pickerTarget() || null}
                      set={val => {
                        pickerTarget.set(val);
                        pickerError.set("");
                      }}
                    />
                  </View>
                  <ChordRecorder
                    id="record-shortcut"
                    value={pickerChord()}
                    idleLabel="Record…"
                    onRecord={chord => {
                      pickerChord.set(chord);
                      pickerError.set("");
                    }}
                    onClear={() => pickerChord.set("")}
                  />
                  <Control
                    id="add-binding"
                    label="Save"
                    disabled={saving() || !pickerChord()}
                    press={() => void addQuickShortcut()}
                  />
                  <IconButton
                    id="shortcut-picker-close"
                    icon="x"
                    size={13}
                    tone="muted"
                    label="Close shortcut picker"
                    press={() => {
                      clearRecording();
                      shortcutPickerOpen.set(false);
                      pickerError.set("");
                    }}
                  />
                </View>
                <If when={pickerError()}>
                  <Text class="text-[11.5px] text-destructive">{pickerError()}</Text>
                </If>
              </View>
            </If>

            {/* Unified Commands & Global Shortcuts Card */}
            <View testID="hotkeys-list" class={`${cardSurface} overflow-hidden`}>
              <If
                when={rows().length > 0}
                else={
                  <View class="py-8 items-center gap-2">
                    <Icon name="keyboard" size={20} tone="muted" />
                    <Text class="text-[12px] text-muted-foreground">No shortcuts or custom commands yet</Text>
                  </View>
                }
              >
                <Each of={rows()} key={r => r.key}>
                  {(row, idx) => (
                    <View
                      testID={`hotkey-row-${row().targetId}`}
                      class={`min-h-[54px] px-3.5 py-2 flex-row items-center gap-2.5 ${
                        idx() === rows().length - 1 ? "" : "border-b border-divider"
                      }`}
                    >
                      <View
                        class={`size-[30px] rounded-[8px] border items-center justify-center ${
                          row().accent
                            ? "bg-primary-soft border-primary-border"
                            : "bg-secondary border-divider"
                        }`}
                      >
                        <Icon
                          name={row().icon}
                          size={14}
                          tone={row().accent ? "primary" : "secondary"}
                        />
                      </View>

                      <View class="flex-1 min-w-0 gap-0.5">
                        <Text class="text-[13px] font-medium text-foreground line-clamp-1">
                          {row().title}
                        </Text>
                        <Text class="text-[12px] text-muted-foreground line-clamp-1">
                          {row().subtitle}
                        </Text>
                      </View>

                      <If when={row().targetId !== "bip.toggle"}>
                        <InlineAliasInput
                          targetId={row().targetId}
                          title={row().title}
                          value={row().alias}
                          disabled={saving()}
                        />
                      </If>

                      <ChordRecorder
                        id={`row-chord-${row().targetId}`}
                        value={row().chord}
                        idleLabel="Record…"
                        compact
                        onRecord={next => void rebindRow(row(), next)}
                        onClear={() => void clearRowChord(row())}
                      />

                      <If when={row().script} else={<View class="w-7" />}>
                        {sc => (
                          <IconButton
                            id={`edit-command-${sc().slug}`}
                            icon="edit"
                            size={13}
                            tone="muted"
                            label={`Edit ${sc().title}`}
                            press={() => {
                              clearRecording();
                              commandEditorTarget.set(sc());
                            }}
                          />
                        )}
                      </If>

                      <IconButton
                        id={row().script ? `delete-command-${row().script!.slug}` : `remove-${row().chord}`}
                        icon="trash"
                        size={13}
                        tone="muted"
                        label={row().script ? `Delete ${row().title}` : `Remove shortcut for ${row().title}`}
                        disabled={saving()}
                        press={() => {
                          if (row().script) deletingScript.set(row().script!);
                          else void clearRowChord(row());
                        }}
                      />
                    </View>
                  )}
                </Each>
              </If>
            </View>

            <DialogBox
              id="delete-command-dialog"
              open={!!deletingScript()}
              title={`Delete ${deletingScript()?.title ?? "command"}?`}
              description="This removes the command script and any shortcut or alias bound to it."
              destructive
              onClose={() => { if (!saving()) deletingScript.set(null); }}
              actions={
                <>
                  <Control
                    id="delete-command-cancel"
                    label="Cancel"
                    disabled={saving()}
                    press={() => deletingScript.set(null)}
                  />
                  <Button
                    testID="delete-command-confirm"
                    accessibilityLabel={`Confirm delete ${deletingScript()?.title ?? "command"}`}
                    disabled={saving()}
                    onPress={() => void confirmDeleteScript()}
                    class="h-7 px-2.5 rounded-[8px] border border-destructive bg-secondary hover:bg-accent focus-visible:bg-accent items-center justify-center disabled:opacity-50"
                  >
                    <Text class="text-[12px] font-medium text-destructive">Delete</Text>
                  </Button>
                </>
              }
            />
          </>
        }
      >
        <CommandEditor
          initial={editingTarget() === "new" ? null : (editingTarget() as ScriptCommand)}
          initialChord={
            editingTarget() && editingTarget() !== "new"
              ? (Object.entries(hotkeysMap()).find(([, v]) => v === (editingTarget() as ScriptCommand).id)?.[0] ?? "")
              : ""
          }
          initialAlias={
            editingTarget() && editingTarget() !== "new"
              ? (aliasesMap()[(editingTarget() as ScriptCommand).id] ?? "")
              : ""
          }
          onCancel={() => commandEditorTarget.set(null)}
          onSaved={() => {
            commandEditorTarget.set(null);
            refreshTick.update(n => n + 1);
          }}
        />
      </If>
    </View>
  );
}
