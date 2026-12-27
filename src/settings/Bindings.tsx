export {
  encodeFileQuicklink,
  formatChordParts,
  keyEventToChord,
  normalizeChord,
} from "../state/chords";
export {
  ChordRecorder,
  clearRecording,
  deliverCapturedShortcut,
  recordingShortcut,
} from "../ui/ChordRecorder";
export {
  HotkeysHeaderActions,
  HotkeysPane,
  ToggleOnboarding,
  commandEditorTarget,
  openKeyboardSettings,
  resetHotkeysView,
  shortcutPickerOpen,
} from "./Hotkeys";
export { QuicklinksPane } from "./Quicklinks";

import { HotkeysPane } from "./Hotkeys";
import { QuicklinksPane } from "./Quicklinks";

export function Bindings(p: { links: boolean }) {
  return p.links ? <QuicklinksPane /> : <HotkeysPane />;
}
