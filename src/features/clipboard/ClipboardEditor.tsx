import { Scroll, Text, View, cleanup, keymap, signal } from "nsh";
import { Dialog, Input } from "nsh/base";
import { Bip } from "bip-native";
import { Control } from "../../ui";
import { frosted } from "../../ui/glass";
import { dialogSurface, inputBase } from "../../ui/tokens";
import type { Draft } from "./types";

export function ClipboardEditor(p: { draft: Draft; close: (saved: boolean) => void }) {
  const multiline = p.draft.action === "edit";
  const title = multiline ? "Edit Clipboard Text" : "Rename Entry";
  const value = signal(p.draft.value);
  const error = signal("");
  const saving = signal(false);
  let disposed = false;
  cleanup(() => { disposed = true; });

  async function saveDraft() {
    if (saving() || (multiline && !value())) return;
    saving.set(true);
    try {
      const result = await Bip.clipboard(p.draft.action, p.draft.id, value(), "") as string;
      if (disposed) return;
      if (result) error.set(result);
      else p.close(true);
    } catch (e) {
      if (!disposed) error.set(String(e));
    } finally {
      if (!disposed) saving.set(false);
    }
  }

  keymap.bind("mod+enter", saveDraft, { when: "always" });
  return (
    <Dialog
      testID="history-editor"
      accessibilityLabel={title}
      style={frosted()}
      class={`m-auto w-[440px] ${dialogSurface} p-4 gap-3`}
      backdropClass="bg-blackout/45"
      closeOnBackdropPress={false}
      closeOnEscape={!saving()}
      onOpenChange={e => { if (!e.open) p.close(false); }}
    >
      <Text class="text-[14px] font-medium text-popover-foreground">{title}</Text>
      <Text class="text-[12px] text-secondary-foreground">
        {multiline ? "Saving replaces original formats with plain text." : "Clear the name to restore the original label."}
      </Text>
      <Input
        testID="history-draft"
        accessibilityLabel={multiline ? "Clipboard text" : "Entry name"}
        autoFocus
        value={value()}
        onChange={e => { value.set(e.value); error.set(""); }}
        multiline={multiline}
        readonly={saving()}
        autoCorrect={false}
        accessibilityState={{ invalid: !!error() }}
        submitBehavior={multiline ? "newline" : "submit"}
        onSubmit={() => saveDraft()}
        class={`${inputBase} ${multiline ? "h-[120px] py-2" : "h-8"}`}
      />
      <If when={error()}>
        <Scroll testID="history-edit-error" accessibilityLabel="Save error" class="max-h-10">
          <Text class="text-[12px] text-destructive" accessibilityLiveRegion="polite">{error()}</Text>
        </Scroll>
      </If>
      <View class="flex-row justify-end gap-2 pt-1">
        <Control id="history-cancel" label="Cancel" press={() => p.close(false)} disabled={saving()} />
        <Control
          id="history-save"
          label={multiline ? "Save" : "Rename"}
          press={saveDraft}
          selected
          disabled={saving() || (multiline && !value())}
        />
      </View>
    </Dialog>
  );
}
