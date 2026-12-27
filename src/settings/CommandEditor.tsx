import { Text, View, keymap, signal } from "nsh";
import { Button, Input } from "nsh/base";
import { FileDialog } from "nsh/desktop";
import { Bip } from "bip-native";
import { message, profile, refresh, save } from "../state/profile";
import { Choices, Control, Dropdown, Icon, IconButton, Toggle, formatShortcutHint, type IconName } from "../ui";
import { cardSurface, inputBase } from "../ui/tokens";
import { normalizeChord } from "../state/chords";
import { ChordRecorder, clearRecording } from "../ui/ChordRecorder";

export type ScriptCommand = {
  id: string;
  slug: string;
  title: string;
  icon?: string | null;
  command: string;
  mode: "silent" | "hud" | "output" | string;
  cwd?: string | null;
  arguments: string[];
  showInSearch: boolean;
};

const ICON_CHOICES: readonly { value: IconName; label: string }[] = [
  { value: "terminal", label: "Terminal" },
  { value: "globe", label: "Globe" },
  { value: "bolt", label: "Bolt" },
  { value: "play", label: "Play" },
  { value: "folder", label: "Folder" },
  { value: "coffee", label: "Coffee" },
  { value: "sliders", label: "Sliders" },
  { value: "sparkles", label: "Sparkles" },
  { value: "search", label: "Search" },
  { value: "lock", label: "Lock" },
  { value: "link", label: "Link" },
  { value: "server", label: "Server" },
  { value: "puzzle", label: "Puzzle" },
  { value: "clock", label: "Clock" },
];

const VALID_ICON_SET = new Set<string>(ICON_CHOICES.map(i => i.value));

export function resolveCommandIcon(icon?: string | null): IconName {
  if (icon && VALID_ICON_SET.has(icon)) return icon as IconName;
  return "terminal";
}

export function CommandEditor(p: {
  initial?: ScriptCommand | null;
  initialChord?: string;
  initialAlias?: string;
  onCancel: () => void;
  onSaved: (saved: ScriptCommand) => void;
}) {
  const title = signal(p.initial?.title ?? "");
  const icon = signal<IconName>(resolveCommandIcon(p.initial?.icon));
  const command = signal(p.initial?.command ?? "");
  const cwd = signal(p.initial?.cwd ?? "");
  const mode = signal<string>(p.initial?.mode ?? "silent");
  const args = signal<string[]>(p.initial?.arguments ? [...p.initial.arguments] : []);
  const showInSearch = signal(p.initial ? p.initial.showInSearch : true);
  const chord = signal(p.initialChord ?? "");
  const alias = signal(p.initialAlias ?? "");
  const saving = signal(false);
  const error = signal("");

  keymap.bind("mod+enter", () => { void submit(); }, { when: "always" });

  async function chooseFolder() {
    try {
      const picked = await FileDialog.openFolder({ directory: cwd().trim() || undefined });
      if (picked) cwd.set(picked);
    } catch {
      // Fall back to manual path entry if folder picker is unavailable.
    }
  }

  function addArgument() {
    if (args().length >= 3) return;
    args.update(list => [...list, ""]);
  }

  function setArgument(index: number, value: string) {
    args.update(list => list.map((item, i) => (i === index ? value : item)));
  }

  function removeArgument(index: number) {
    args.update(list => list.filter((_, i) => i !== index));
  }

  async function submit() {
    if (saving()) return;
    const trimmedTitle = title().trim();
    const trimmedCommand = command().trim();
    if (!trimmedTitle) {
      error.set("Enter a command name.");
      return;
    }
    if (!trimmedCommand) {
      error.set("Enter a shell command to run.");
      return;
    }
    const nextChord = normalizeChord(chord());
    const prevChord = normalizeChord(p.initialChord ?? "");
    if (nextChord && nextChord !== prevChord) {
      const existingHotkeys = profile()?.values?.hotkeys ?? {};
      const taken = Object.entries(existingHotkeys).some(([k, v]) => {
        if (!v) return false;
        if (p.initial && v === p.initial.id) return false;
        return normalizeChord(k) === nextChord;
      });
      if (taken) {
        error.set("That shortcut is already assigned to another command.");
        return;
      }
    }

    saving.set(true);
    error.set("");
    clearRecording();
    try {
      const saved = await Bip.request({
        method: "commands.save",
        slug: p.initial?.slug ?? null,
        title: trimmedTitle,
        icon: icon(),
        command: trimmedCommand,
        mode: mode(),
        cwd: cwd().trim() || null,
        arguments: args().map(a => a.trim()).filter(Boolean),
        showInSearch: showInSearch(),
      }) as ScriptCommand;

      if (nextChord && nextChord !== prevChord) {
        const savedChord = await save("hotkeys", nextChord, saved.id);
        if (!savedChord) {
          error.set(message() || "Could not save shortcut.");
          return;
        }
      }
      if (prevChord && prevChord !== nextChord) {
        const clearedChord = await save("hotkeys", prevChord, null);
        if (!clearedChord) {
          error.set(message() || "Could not clear previous shortcut.");
          return;
        }
      }

      const trimmedAlias = alias().trim();
      const prevAlias = (p.initialAlias ?? "").trim();
      if (trimmedAlias !== prevAlias) {
        const savedAlias = await save("aliases", saved.id, trimmedAlias || null);
        if (!savedAlias) {
          error.set(message() || "Could not save alias.");
          return;
        }
      }

      const refreshed = await refresh("config");
      if (!refreshed) {
        error.set(message() || "Could not reload configuration.");
        return;
      }
      p.onSaved(saved);
    } catch (e) {
      error.set(String(e).replace(/^(Error: )+/, ""));
    } finally {
      saving.set(false);
    }
  }

  return (
    <View testID="command-editor" class="gap-3.5">
      {/* Top bar */}
      <View class="flex-row items-center justify-between gap-2">
        <View class="flex-row items-center gap-2">
          <IconButton
            id="command-editor-back"
            icon="arrow-left"
            size={14}
            tone="secondary"
            label="Back to Hotkeys"
            press={() => {
              clearRecording();
              p.onCancel();
            }}
            class="border border-divider bg-secondary/50"
          />
          <Text class="text-[14px] font-medium text-foreground">
            {p.initial ? `Edit ${p.initial.title}` : "New Command"}
          </Text>
        </View>

        <Button
          testID="command-save"
          accessibilityLabel="Save Command"
          disabled={saving()}
          onPress={() => void submit()}
          class="h-7 px-3 rounded-[8px] bg-primary border border-primary hover:opacity-90 focus-visible:border-ring flex-row items-center gap-1.5 disabled:opacity-50"
        >
          <Text class="text-[12px] font-medium text-primary-foreground">
            {saving() ? "Saving…" : "Save Command"}
          </Text>
          <Text class="text-[10.5px] text-primary-foreground/75">{formatShortcutHint("⌘↵")}</Text>
        </Button>
      </View>

      <If when={error()}>
        <View class="px-3 py-2 rounded-[10px] bg-secondary border border-destructive flex-row items-center gap-2">
          <Icon name="alert" size={13} tone="destructive" />
          <Text role="alert" class="flex-1 text-[12px] text-destructive">{error()}</Text>
        </View>
      </If>

      {/* Main Command Form */}
      <View class={`${cardSurface} p-4 gap-3.5`}>
        {/* Name & Icon */}
        <View class="flex-row items-center gap-3">
          <Text class="w-[104px] text-right text-[12px] text-secondary-foreground">Name &amp; Icon</Text>
          <View class="flex-1 flex-row items-center gap-2">
            <Input
              testID="command-name"
              accessibilityLabel="Command name"
              placeholder="Helium (MCP)"
              autoFocus
              value={title()}
              onChange={e => {
                title.set(e.value);
                if (error()) error.set("");
              }}
              class={`flex-1 ${inputBase}`}
            />
            <View class="w-[120px] flex-row items-center gap-1.5">
              <View class="size-7 rounded-[7px] bg-secondary border border-divider items-center justify-center">
                <Icon name={icon()} size={14} tone="foreground" />
              </View>
              <View class="flex-1">
                <Dropdown
                  id="command-icon"
                  label="Command icon"
                  options={ICON_CHOICES.map(i => ({ value: i.value, label: i.label }))}
                  value={icon()}
                  set={v => icon.set(resolveCommandIcon(v))}
                />
              </View>
            </View>
          </View>
        </View>

        {/* Shell Command */}
        <View class="flex-row items-start gap-3">
          <Text class="w-[104px] pt-1.5 text-right text-[12px] text-secondary-foreground">Command</Text>
          <View class="flex-1 gap-1.5">
            <Input
              testID="command-body"
              accessibilityLabel="Shell command"
              placeholder='open -a "Helium" --args --remote-debugging-port=9222'
              multiline
              value={command()}
              onChange={e => {
                command.set(e.value);
                if (error()) error.set("");
              }}
              class="h-24 rounded-[8px] bg-input px-2.5 py-2 text-[12px] text-foreground placeholder:text-muted-foreground border border-border"
            />
          </View>
        </View>

        {/* Hotkey & Alias */}
        <View class="flex-row items-center gap-3">
          <Text class="w-[104px] text-right text-[12px] text-secondary-foreground">Shortcut</Text>
          <View class="flex-1 flex-row items-center gap-2">
            <ChordRecorder
              id="command-hotkey"
              value={chord()}
              idleLabel="Record…"
              compact
              onRecord={next => {
                chord.set(next);
                if (error()) error.set("");
              }}
              onClear={() => chord.set("")}
            />
            <Input
              testID="command-alias"
              accessibilityLabel="Command alias"
              placeholder="Alias (optional)"
              value={alias()}
              onChange={e => alias.set(e.value)}
              class={`w-[144px] ${inputBase}`}
            />
          </View>
        </View>

        {/* Run In */}
        <View class="flex-row items-center gap-3">
          <Text class="w-[104px] text-right text-[12px] text-secondary-foreground">Run In</Text>
          <View class="flex-1 flex-row items-center gap-2">
            <Input
              testID="command-cwd"
              accessibilityLabel="Working folder"
              placeholder="Home folder"
              value={cwd()}
              onChange={e => cwd.set(e.value)}
              class={`flex-1 ${inputBase}`}
            />
            <Control id="command-cwd-choose" label="Choose…" press={() => void chooseFolder()} />
          </View>
        </View>

        {/* Output Mode */}
        <View class="flex-row items-center gap-3">
          <Text class="w-[104px] text-right text-[12px] text-secondary-foreground">Output</Text>
          <Choices
            id="command-mode"
            options={{ silent: "Silent", hud: "HUD", output: "Output" }}
            value={mode()}
            set={mode.set}
          />
        </View>

        {/* Arguments */}
        <View class="flex-row items-start gap-3">
          <Text class="w-[104px] pt-1 text-right text-[12px] text-secondary-foreground">Arguments</Text>
          <View class="flex-1 gap-2">
            <Each of={args()}>
              {(arg, idx) => (
                <View class="flex-row items-center gap-1.5">
                  <Input
                    testID={`command-arg-${idx()}`}
                    accessibilityLabel={`Argument ${idx() + 1}`}
                    placeholder={`Argument ${idx() + 1} label`}
                    value={arg()}
                    onChange={e => setArgument(idx(), e.value)}
                    class={`flex-1 ${inputBase}`}
                  />
                  <IconButton
                    id={`command-arg-remove-${idx()}`}
                    icon="x"
                    size={12}
                    tone="muted"
                    label={`Remove argument ${idx() + 1}`}
                    press={() => removeArgument(idx())}
                  />
                </View>
              )}
            </Each>
            <If when={args().length < 3}>
              <View class="flex-row items-center">
                <Button
                  testID="command-add-arg"
                  accessibilityLabel="Add Argument"
                  onPress={addArgument}
                  class="h-7 px-2.5 rounded-[7px] bg-secondary border border-divider hover:bg-accent focus-visible:bg-accent flex-row items-center gap-1.5"
                >
                  <Icon name="plus" size={11} tone="secondary" />
                  <Text class="text-[12px] text-foreground">Add Argument</Text>
                </Button>
              </View>
            </If>
          </View>
        </View>

        {/* Show in root search */}
        <View class="flex-row items-center gap-3 pt-2 border-t border-divider">
          <Text class="w-[104px] text-right text-[12px] text-secondary-foreground">Root Search</Text>
          <View class="flex-1 flex-row items-center justify-between gap-2">
            <Text class="text-[12px] text-muted-foreground">List alongside apps and commands</Text>
            <Toggle
              id="command-show-in-search"
              label="Show in root search"
              checked={showInSearch()}
              set={showInSearch.set}
            />
          </View>
        </View>
      </View>
    </View>
  );
}
