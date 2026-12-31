import { Text, View, computed, linkedSignal, signal, type InputRef, type ViewRef } from "nsh";
import { encodeFileQuicklink } from "../state/chords";
import { assignment, profile, save } from "../state/profile";
import { Control, Field, Option } from "../ui/Controls";
import { cardSurface } from "../ui/tokens";

const values = () => profile()?.values;

export function QuicklinksPane() {
  const table = "quicklinks" as const;
  const defaults = (): Record<string, string> => profile()?.sites ?? {};
  const list = computed(() => ({ ...defaults(), ...values()?.[table] }));

  const assignedShortcut = computed(() => {
    const entry = assignment();
    return entry?.id.startsWith("link:") ? entry.id.slice(5) : "";
  });
  const duplicate = linkedSignal(() => {
    const entry = assignment();
    return entry?.id.startsWith("duplicate:") ? entry.id.slice(10) : "";
  });
  const initialAddress = computed(() => {
    const entry = assignment();
    if (entry?.group === "Files") return encodeFileQuicklink(entry.target);
    const id = duplicate() || assignedShortcut();
    return id ? (list()[id] ?? "") : "";
  });

  const target = linkedSignal(() => initialAddress());
  const key = linkedSignal(() => assignedShortcut());
  const editing = linkedSignal(() => assignedShortcut());
  const saving = signal(false);
  const tried = signal(false);
  let editor: ViewRef | undefined, keyField: InputRef | undefined, targetField: InputRef | undefined;

  const name = () => key().trim().toLowerCase() === editing().toLowerCase() ? editing() : key().trim().toLowerCase();
  const keyError = () => {
    if (!name()) return "Enter a shortcut.";
    if (name() !== editing()) {
      const candidate = name();
      const taken = Object.keys(list()).some(k => list()[k] && k.toLowerCase() === candidate);
      if (taken) return "That shortcut is already assigned. Edit or remove it first.";
    }
    return "";
  };
  const error = () => !tried() ? "" : keyError() || (!target().trim() ? "Enter a URL template." : "");

  function edit(id = "") {
    tried.set(false);
    duplicate.set("");
    editing.set(id);
    key.set(id);
    target.set(id ? list()[id] || defaults()[id] || "" : "");
    if (id) {
      editor?.reveal({ animated: false });
      targetField?.focus();
    }
  }

  async function add() {
    if (saving()) return;
    tried.set(true);
    if (error()) return (keyError() ? keyField : targetField)?.focus();
    const id = name(), value = target().trim();
    saving.set(true);
    const ok = await save(table, id, value);
    saving.set(false);
    if (ok && values()?.[table]?.[id] === value && name() === id && target().trim() === value) {
      assignment.set(undefined);
      edit();
    }
  }

  async function remove(id: string) {
    saving.set(true);
    const ok = await save(table, id, Object.hasOwn(defaults(), id) && list()[id] ? "" : null);
    saving.set(false);
    if (ok && editing() === id) edit();
  }

  return (
    <View class="gap-3.5" ref={ref => { editor = ref; }}>
      <View class={`${cardSurface} px-4 py-3 gap-3`}>
        <View class="gap-1">
          <Text class="text-[13px] font-medium text-foreground line-clamp-1">
            {editing() ? `Edit ${editing()}` : duplicate() ? `Duplicate ${duplicate()}` : "New Quicklink"}
          </Text>
          <Text class="text-[12px] text-muted-foreground">
            Use {"{query}"} or {"{argument}"} for typed text, {"{date}"} for today, or {"{clipboard}"} for approved clipboard text.
          </Text>
        </View>

        <View class="flex-row items-end gap-2">
          <View class="flex-row w-28">
            <Field
              id="binding-key"
              label="Shortcut"
              example="docs"
              value={key()}
              set={key.set}
              inputRef={ref => { keyField = ref; }}
              invalid={tried() && !!keyError()}
              submit={() => targetField?.focus()}
            />
          </View>
          <Field
            id="binding-target"
            label="URL template"
            example="https://example.com/{query}"
            value={target()}
            set={target.set}
            inputRef={ref => { targetField = ref; }}
            invalid={tried() && !target().trim()}
            submit={add}
          />
          <If when={editing() || duplicate()}>
            <Control id="cancel-binding" label="Cancel" disabled={saving()} press={() => edit()} />
          </If>
          <Control
            id="add-binding"
            label={editing() && name() !== editing() ? "Save as new" : "Save"}
            disabled={saving()}
            press={add}
          />
        </View>

        <If when={error()}>
          <Text role="alert" class="text-destructive text-[12px]">{error()}</Text>
        </If>
      </View>

      <View class={`${cardSurface} px-4 py-1`}>
        <If
          when={Object.keys(list()).length > 0}
          else={
            <View class="py-4 items-center">
              <Text class="text-[12px] text-muted-foreground">No quicklinks yet.</Text>
            </View>
          }
        >
          <Each of={Object.keys(list())}>
            {(id, idx) => (
              <Option title={id()} note={list()[id()] || "Disabled"} last={idx() === Object.keys(list()).length - 1}>
                <Control id={`edit-${id()}`} label="Edit" subject={id()} press={() => edit(id())} />
                <View class="w-20">
                  <Control
                    id={`remove-${id()}`}
                    label={Object.hasOwn(defaults(), id()) ? list()[id()] ? "Disable" : "Restore" : "Remove"}
                    subject={id()}
                    disabled={saving()}
                    press={() => remove(id())}
                  />
                </View>
              </Option>
            )}
          </Each>
        </If>
      </View>
    </View>
  );
}
