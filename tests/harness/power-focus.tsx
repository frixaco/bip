import { mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { KeepAwake } from "../../src/settings/KeepAwake";

// Stand in for the window macOS brings forward when a system authorization dialog exits.
mount(() => (
  <>
    <Window id="main">
      <Text>Other window</Text>
    </Window>
    <Window id="settings">
      <View onTouchEndCapture={() => Window.get("main")?.focus()}>
        <KeepAwake />
      </View>
    </Window>
  </>
));
