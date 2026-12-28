import { Storage, cleanup, host, mount, Text } from "nsh";
import { Window } from "nsh/desktop";
import { SettingsWindow } from "../../src/settings/Settings";
import { deliverCapturedShortcut } from "../../src/settings/Bindings";
import { runPower } from "../../src/state/power";
import { refresh, section } from "../../src/state/profile";

function SettingsHost() {
  cleanup(host.on("hotkey-captured", raw => {
    if (typeof raw === "string") deliverCapturedShortcut(raw);
  }));

  void refresh("start").then(async () => {
    await runPower("status").catch(() => {});
    const initial = await Storage.getItem("harness.section").catch(() => null);
    section.set(initial || "general");
  });

  return (
    <>
      <Window id="main" title="Settings Host">
        <Text>Host</Text>
      </Window>
      <SettingsWindow close={() => section.set("")} />
    </>
  );
}

mount(() => <SettingsHost />);
