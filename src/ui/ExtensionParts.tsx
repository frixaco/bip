import { Scroll, Text, View } from "nsh";
import { Button } from "nsh/base";
import type { ExtensionVerifyResult, GuestExtension } from "../state/profile";
import { Control, DialogBox, Icon, IconButton } from "./index";

export function ExtensionVerifyBanner(p: {
  id: string;
  dismissId: string;
  dismissLabel: string;
  result: ExtensionVerifyResult;
  includePermissions?: boolean;
  onDismiss: () => void;
}) {
  const summary = () => {
    const res = p.result;
    if (!res.ok) return res.error || "Verification failed";
    const entries = `${res.entries} ${res.entries === 1 ? "entry" : "entries"}`;
    if (p.includePermissions && res.permissions.length > 0) {
      const perms = `${res.permissions.length} ${res.permissions.length === 1 ? "permission" : "permissions"}`;
      return `Verified · ${entries} · ${perms}`;
    }
    return `Verified · ${entries}`;
  };
  return (
    <View
      testID={p.id}
      class={`px-2.5 py-1.5 rounded-[8px] bg-secondary border flex-row items-center gap-2 ${
        p.result.ok ? "border-primary-border" : "border-destructive"
      }`}
    >
      <Icon
        name={p.result.ok ? "check" : "alert"}
        size={12}
        tone={p.result.ok ? "primary" : "destructive"}
      />
      <Text class={`flex-1 text-[11px] select-text ${p.result.ok ? "text-foreground" : "text-destructive"}`}>
        {summary()}
      </Text>
      <IconButton
        id={p.dismissId}
        icon="x"
        size={11}
        tone="muted"
        label={p.dismissLabel}
        class="size-5"
        press={p.onDismiss}
      />
    </View>
  );
}

export function ExtensionLogsDrawer(p: {
  id: string;
  extName: string;
  logs: readonly string[];
  maxHeightClass?: string;
  lineTestIdPrefix?: string;
}) {
  return (
    <View testID={p.id} class="px-2.5 py-2 rounded-[8px] bg-secondary border border-divider">
      <If
        when={p.logs.length > 0}
        else={<Text class="text-[11px] text-muted-foreground">No runtime logs yet</Text>}
      >
        <Scroll class={p.maxHeightClass ?? "max-h-36"} contentClass="gap-1">
          <Each of={p.logs}>
            {(line, idx) => (
              <Text
                testID={p.lineTestIdPrefix ? `${p.lineTestIdPrefix}-${p.extName}-${idx()}` : undefined}
                class="text-[11px] text-secondary-foreground select-text"
              >
                {line()}
              </Text>
            )}
          </Each>
        </Scroll>
      </If>
    </View>
  );
}

export function ExtensionRemoveDialog(p: {
  id: string;
  cancelId: string;
  confirmId: string;
  verb: "Remove" | "Delete";
  target: GuestExtension | undefined;
  description: string;
  busy: boolean;
  pending: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <DialogBox
      id={p.id}
      open={!!p.target}
      title={`${p.verb} ${p.target?.title ?? "extension"}?`}
      description={p.description}
      destructive
      onClose={() => { if (!p.pending) p.onCancel(); }}
      actions={
        <>
          <Control
            id={p.cancelId}
            label="Cancel"
            disabled={p.busy}
            press={p.onCancel}
          />
          <Button
            testID={p.confirmId}
            accessibilityLabel={`Confirm ${p.verb.toLowerCase()} ${p.target?.title ?? "extension"}`}
            disabled={p.busy}
            onPress={p.onConfirm}
            class="h-7 px-2.5 rounded-[8px] border border-destructive bg-secondary hover:bg-accent focus-visible:bg-accent items-center justify-center disabled:opacity-50"
          >
            <Text class="text-[12px] font-medium text-destructive">{p.verb}</Text>
          </Button>
        </>
      }
    />
  );
}
