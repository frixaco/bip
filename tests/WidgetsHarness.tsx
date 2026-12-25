import { cleanup, host, mount } from "nsh";
import { Window } from "nsh/desktop";
import { Palette } from "../src/palette/Palette";
import { cardActions, refresh, type ExtensionCardAction } from "../src/state/profile";
import { size } from "../src/ui/tokens";

mount(() => {
  cleanup(
    host.on("launcher-event", raw => {
      if (!raw || typeof raw !== "object") return;
      const ev = raw as { kind?: string; widget?: string; actions?: ExtensionCardAction[] };
      if (ev.kind === "card-actions" && typeof ev.widget === "string" && ev.widget) {
        const next = Array.isArray(ev.actions) ? ev.actions : [];
        cardActions.update(prev => ({ ...prev, [ev.widget!]: next }));
      }
    }),
  );

  void refresh("start");

  return (
    <Window id="main" title="Bip" defaultSize={size}>
      <Palette
        visible
        focused
        hide={() => {}}
        show={() => {}}
        settings={() => {}}
        connect={() => {}}
        clean={() => {}}
      />
    </Window>
  );
});
