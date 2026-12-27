import { Text, View, cleanup, signal } from "nsh";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { capabilities, message } from "../state/profile";
import { Chip, Control } from "../ui/Controls";
import { Icon } from "../ui/Icons";
import { cardSurface } from "../ui/tokens";

export function Accessibility(p: { id: string; onGrant?: () => Promise<unknown> }) {
  const win = currentWindow();
  const granted = signal(false);
  let deadline = 0;
  let revision = 0;
  let timer: ReturnType<typeof setTimeout>;
  let disposed = false;
  const fail = (error: unknown) => message.set(String(error));
  async function check() {
    const current = ++revision;
    clearTimeout(timer);
    const access = await Bip.request({ method: "accessibility.status" }) as { granted: boolean; settingsFront: boolean };
    if (disposed || current !== revision) return;
    granted.set(access.granted);
    if (access.granted) {
      // Only return from the permission pane, never interrupt another app.
      const restore = Date.now() < deadline && access.settingsFront && win.state()?.visible;
      deadline = 0;
      if (restore) win.focus();
      await p.onGrant?.();
    } else if (Date.now() < deadline) {
      timer = setTimeout(() => check().catch(fail), 750);
    }
  }
  async function request() {
    await Bip.provider("accessibility");
    if (disposed) return;
    deadline = Date.now() + 120_000;
    await check();
  }
  cleanup(win.on("focusChange", ({ focused }) => { if (focused) void check().catch(fail); }));
  cleanup(() => { disposed = true; clearTimeout(timer); });
  void check().catch(fail);

  return (
    <View testID={`accessibility-card-${p.id}`} class={`${cardSurface} px-4 py-3 gap-2.5`}>
      <View class="flex-row items-center gap-3">
        <View class="size-8 rounded-[8px] bg-secondary border border-divider items-center justify-center">
          <Icon name={granted() ? "unlock" : "lock"} size={15} tone={granted() ? "primary" : "secondary"} />
        </View>
        <View class="flex-1 gap-0.5">
          <Text class="text-[13px] font-medium text-foreground">Accessibility</Text>
          <Text class="text-[11px] text-muted-foreground">
            {granted()
              ? "Bip can control the entire Mac."
              : `In ${capabilities().settingsAppName}, click + and search This Mac for Bip. Double-click the app icon, then choose Override System Protections.`}
          </Text>
        </View>
        <If
          when={granted()}
          else={<Control id={p.id} label="Open Settings" press={() => request().catch(fail)} />}
        >
          <Chip id={`${p.id}-allowed`} label="Allowed" icon="check" tone="primary" />
        </If>
      </View>
      <If when={!granted()}>
        <View class="flex-row justify-end">
          <Control id="reveal-bip" label={`Show Bip in ${capabilities().fileManagerName}`} press={() => Bip.provider("reveal-bip").catch(fail)} />
        </View>
      </If>
    </View>
  );
}
