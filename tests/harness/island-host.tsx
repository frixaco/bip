import { cleanup, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Island } from "../../src/island";
import { runPower } from "../../src/state/power";
import { profile, refresh } from "../../src/state/profile";

function IslandHost() {
  const revision = signal(0);
  const settingsOpened = signal(0);
  let disposed = false;
  cleanup(() => { disposed = true; });

  void refresh("start").then(() => {
    if (!disposed) void runPower("status").catch(() => {});
  });

  return (
    <>
      <Window id="main" title="Island Host">
        <View class="flex-1 p-4 gap-2">
          <Text>Keep Awake</Text>
          <Text>{`Settings opened: ${settingsOpened()}`}</Text>
        </View>
      </Window>
      <If when={profile()?.values.island?.enabled}>
        <Island
          revision={revision()}
          openOn={profile()?.values.island?.open_on ?? "hover"}
          settings={() => settingsOpened.update(n => n + 1)}
        />
      </If>
    </>
  );
}

mount(() => <IslandHost />);
