import { mount, signal } from "nsh";
import { Application, Window, displays } from "nsh/desktop";
import { Bip } from "bip-native";
import { Palette } from "./src/palette/Palette";
import { size } from "./src/ui/tokens";

function position() {
  const area = displays()[0]?.visibleBounds;
  if (!area) return "center" as const;
  return {
    x: Math.round(area.origin.x + (area.size.width - size.width) / 2),
    y: Math.round(area.origin.y + area.size.height * 0.18),
  };
}

function App() {
  Application.setQuitMode("explicit");
  const unavailable = signal(false);
  const reset = signal(0);
  let hiddenAt = 0;

  function hide(clean = false) {
    if (unavailable()) return Application.quit();
    hiddenAt = clean ? 0 : Date.now();
    Window.get("main")?.hide();
  }

  function show() {
    const win = Window.get("main");
    if (Date.now() - hiddenAt > 30000) reset.update(n => n + 1);
    const origin = position();
    if (origin !== "center") win?.setBounds({ origin });
    win?.show();
    win?.focus();
  }

  Application.on("reopen", show);
  Bip.onToggle(error => {
    if (error) unavailable.set(true);
    else if (Window.get("main")?.state()?.visible) hide();
    else show();
  });

  return (
    <Window id="main" title="Bip Prototype" kind="popup" transparent shadow
      defaultSize={size} defaultPosition={position()} closeOnEscape={false}
      closeOnBlur={false} closeOnPress={false} onClosePress={() => hide()}
      onFocusChange={({ focused }) => { if (!focused && Window.get("main")?.state()?.visible) hide(); }}>
      <Palette hide={hide} reset={reset()} unavailable={unavailable()} />
    </Window>
  );
}

mount(App);
