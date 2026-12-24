import { Text, View, cleanup, signal } from "nsh";
import { currentWindow } from "nsh/desktop";
import { Bip } from "bip-native";
import { message } from "../state/profile";
import { Control, Option } from "../ui/Controls";

export function Accessibility(p: { id: string; onGrant?: () => Promise<void> }) {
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
  return <View>
    <Option title="Accessibility" note={granted() ? "Bip can control the entire Mac." : "In System Settings, click + and search This Mac for Bip Prototype. Double-click the app icon, then choose Override System Protections."}>
      <If when={granted()} else={<Control id={p.id} label="Open Settings" press={() => request().catch(fail)} />}>
        <Text class="text-[13px] text-primary">Allowed</Text>
      </If>
    </Option>
    <If when={!granted()}>
      <View class="flex-row justify-end pt-1">
        <Control id="reveal-bip" label="Show Bip in Finder" press={() => Bip.provider("reveal-bip").catch(fail)} />
      </View>
    </If>
  </View>;
}
