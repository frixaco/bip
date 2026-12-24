import { Text, View, computed, signal, type InputRef, type ViewRef } from "nsh";
import { assignment, profile, save } from "../state/profile";
import { Control, Field, Option } from "../ui/Controls";

const values = () => profile()?.values;

export function Bindings(p: { links: boolean }) {
  const entry = assignment();
  const table = p.links ? "quicklinks" : "hotkeys";
  const defaults = (): Record<string, string> => p.links ? profile()?.sites ?? {} : {};
  const list = computed(() => ({ ...defaults(), ...values()?.[table] }));
  const shortcut = p.links && entry?.id.startsWith("link:") ? entry.id.slice(5) : "";
  const duplicate = signal(p.links && entry?.id.startsWith("duplicate:") ? entry.id.slice(10) : "");
  const address = entry?.group === "Files" ? `file://${entry.target.split("/").map(encodeURIComponent).join("/")}` : list()[duplicate() || shortcut] ?? "";
  const command = entry?.kind === "Application" ? `app:${entry.id}` : entry?.id ?? "bip.toggle";
  const target = signal(p.links ? address : command);
  const key = signal(shortcut);
  const editing = signal(shortcut);
  const alias = signal(entry ? values()?.aliases?.[entry.id] ?? "" : "");
  const setAlias = () => save("aliases", entry!.id, alias().trim() || null);
  const saving = signal(false);
  const tried = signal(false);
  let editor: ViewRef | undefined, keyField: InputRef | undefined, targetField: InputRef | undefined;

  // TOML keys are case-sensitive, even when two hotkey spellings mean the same chord.
  const name = () => key().trim().toLowerCase() === editing().toLowerCase() ? editing() : key().trim().toLowerCase();
  const keyError = () => !name() ? "Enter a shortcut." : name() !== editing() && Object.keys(list()).some(k => k.toLowerCase() === name() && list()[k])
    ? "That shortcut is already assigned. Edit or remove it first." : "";
  const error = () => !tried() ? "" : keyError() || (!target().trim() ? p.links ? "Enter a URL template." : "Enter a command ID." : "");
  function edit(id = "") {
    tried.set(false);
    duplicate.set("");
    editing.set(id);
    key.set(id);
    target.set(id ? list()[id] || defaults()[id] || "" : p.links ? "" : command);
    if (id) {
      editor?.reveal({ animated: false });
      targetField?.focus();
    }
  }
  async function add() {
    if (saving()) return;
    tried.set(true);
    if (error()) return (keyError() ? keyField : targetField)?.focus();
    const id = name(), value = target().trim(), prev = editing(), before = profile();
    saving.set(true);
    await save(table, id, value);
    if (!p.links && prev && prev !== id && values()?.[table]?.[id] === value) {
      await save(table, prev, null);
    }
    saving.set(false);
    // A successful edit can still report a warning about another binding.
    if (profile() !== before && values()?.[table]?.[id] === value && name() === id && target().trim() === value) edit();
  }
  async function remove(id: string) {
    const before = profile();
    saving.set(true);
    await save(table, id, Object.hasOwn(defaults(), id) && list()[id] ? "" : null);
    saving.set(false);
    if (profile() !== before && editing() === id) edit();
  }
  return <View class="gap-2" ref={ref => editor = ref}>
    <Option title={editing() ? `Edit ${editing()}` : duplicate() ? `Duplicate ${duplicate()}` : p.links ? "Site shortcuts" : entry?.label ?? "Global shortcuts"}
      note={p.links ? "Use {query} or {argument} for typed text, {date} for today, or {clipboard} for text you approve before opening an HTTPS link." : "In the launcher, select a result and press ⇧⌘, to assign a hotkey or alias."}>
      <If when={editing() || duplicate()}><Control id="cancel-binding" label="Cancel" press={() => edit()} /></If>
    </Option>
    <View class="flex-row items-end gap-2">
      <View class={p.links ? "flex-row w-28" : "flex-row w-36"}>
        <Field id="binding-key" label={p.links ? "Shortcut" : "Hotkey"} example={p.links ? "docs" : "cmd+space"}
          value={key()} set={key.set} inputRef={ref => keyField = ref} invalid={tried() && !!keyError()} submit={() => targetField?.focus()} />
      </View>
      <Field id="binding-target" label={p.links ? "URL template" : "Command ID"} example={p.links ? "https://example.com/{query}" : "bip.toggle"}
        value={target()} set={target.set} inputRef={ref => targetField = ref} invalid={tried() && !target().trim()} submit={add} />
      <Control id="add-binding" label={p.links && editing() && name() !== editing() ? "Save as new" : "Save"} disabled={saving()} press={add} />
    </View>
    <If when={error()}><Text class="text-destructive text-[12px]">{error()}</Text></If>
    <If when={entry && !p.links && !editing()}>
      <View class="flex-row gap-2">
        <Field id="alias" label="Search alias" value={alias()} set={alias.set} submit={setAlias} />
        <Control id="set-alias" label="Set alias" press={setAlias} />
      </View>
    </If>
    <Each of={Object.keys(list())}>{id => <Option title={id()} note={list()[id()] || "Disabled"}>
      <Control id={`edit-${id()}`} label="Edit" subject={id()} press={() => edit(id())} />
      <Control id={`remove-${id()}`} label={Object.hasOwn(defaults(), id()) ? list()[id()] ? "Disable" : "Restore" : "Remove"}
        subject={id()} disabled={saving()} press={() => remove(id())} />
    </Option>}</Each>
  </View>;
}
