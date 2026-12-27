import { capabilities, type PlatformCapabilities } from "./profile";

type CommandSpec = {
  label: string;
  mac?: string;
  windows?: string;
  other?: string;
};

export const commands: Record<string, CommandSpec> = {
  view: { label: "Open" },
  run: { label: "Run" },
  start: { label: "Start" },
  toggle: { label: "Toggle" },
  stop: { label: "Stop" },
  extend: { label: "Extend" },
  extension: { label: "Run" },
  insert: { label: "Use in Search" },
  assign: { label: "Set Hotkey or Alias", mac: "shift+mod+,", windows: "ctrl+shift+,", other: "ctrl+shift+," },
  deeplink: { label: "Copy Bip Link" },
  exclude: { label: "Hide from Search", mac: "shift+mod+d", windows: "ctrl+shift+d", other: "ctrl+shift+d" },
  forget: { label: "Reset Ranking" },
  hide: { label: "Hide App", mac: "shift+mod+h", windows: "ctrl+shift+h", other: "ctrl+shift+h" },
  "quit-app": { label: "Quit App", mac: "ctrl+shift+q", windows: "ctrl+shift+q", other: "ctrl+shift+q" },
  "force-quit": { label: "Force Quit App", mac: "ctrl+alt+shift+q", windows: "ctrl+alt+shift+q", other: "ctrl+alt+shift+q" },
  "restart-app": { label: "Restart App", mac: "mod+r", windows: "ctrl+r", other: "ctrl+r" },
  contents: { label: "Show Package Contents", mac: "alt+mod+i" },
  uninstall: { label: "Uninstall…" },
  info: { label: "Get Info", mac: "shift+mod+i", windows: "alt+enter", other: "alt+enter" },
  "open-with": { label: "Open With…", mac: "alt+mod+o", windows: "ctrl+alt+o", other: "ctrl+alt+o" },
  "copy-file": { label: "Copy File", mac: "shift+mod+c", windows: "ctrl+shift+c", other: "ctrl+shift+c" },
  "paste-file": { label: "Paste File", mac: "shift+mod+v", windows: "ctrl+shift+v", other: "ctrl+shift+v" },
  share: { label: "Share…" },
  "save-link": { label: "Save as Quicklink…" },
  "edit-link": { label: "Edit Quicklink…", mac: "mod+e", windows: "ctrl+e", other: "ctrl+e" },
  "duplicate-link": { label: "Duplicate Quicklink…", mac: "mod+d", windows: "ctrl+d", other: "ctrl+d" },
  "delete-link": { label: "Delete Quicklink…", mac: "ctrl+x", windows: "ctrl+x", other: "ctrl+x" },
  fill: { label: "Enter Query" },
  "move-up": { label: "Move Favorite Up", mac: "shift+mod+up", windows: "ctrl+shift+up", other: "ctrl+shift+up" },
  "move-down": { label: "Move Favorite Down", mac: "shift+mod+down", windows: "ctrl+shift+down", other: "ctrl+shift+down" },
  "quick-look": { label: "Quick Look", mac: "mod+y" },
  duplicate: { label: "Duplicate", mac: "mod+d", windows: "ctrl+d", other: "ctrl+d" },
  terminal: { label: "Open in Terminal" },
  hidden: { label: "Show Hidden Files", mac: "shift+mod+.", windows: "ctrl+shift+.", other: "ctrl+shift+." },
  trash: { label: "Move to Trash", mac: "ctrl+x", windows: "ctrl+x", other: "ctrl+x" },
  edit: { label: "Edit Script", mac: "mod+e", windows: "ctrl+e", other: "ctrl+e" },
  open: { label: "Open" },
  reveal: { label: "Show in Finder" },
  name: { label: "Copy Name", mac: "ctrl+mod+c", windows: "ctrl+shift+n", other: "ctrl+shift+n" },
  path: { label: "Copy Path", mac: "alt+mod+c", windows: "ctrl+alt+c", other: "ctrl+alt+c" },
  bundle: { label: "Copy Bundle ID", mac: "shift+mod+c", windows: "ctrl+shift+c", other: "ctrl+shift+c" },
  favorite: { label: "Add to Favorites", mac: "mod+f", windows: "ctrl+f", other: "ctrl+f" },
  unfavorite: { label: "Remove from Favorites", mac: "mod+f", windows: "ctrl+f", other: "ctrl+f" },
  copy: { label: "Copy Answer" },
  paste: { label: "Paste Answer", mac: "mod+enter", windows: "ctrl+enter", other: "ctrl+enter" },
  history: { label: "Calculator History" },
  rates: { label: "Refresh Rates" },
  unformatted: { label: "Copy Unformatted", mac: "alt+mod+c", windows: "ctrl+alt+c", other: "ctrl+alt+c" },
  swap: { label: "Swap Units" },
  equation: { label: "Copy Equation", mac: "alt+shift+mod+c", windows: "ctrl+alt+shift+c", other: "ctrl+alt+shift+c" },
  use: { label: "Use Answer in Search" },
  link: { label: "Copy Link" },
  quit: { label: "Quit Bip" },
};

function commandShortcut(command: CommandSpec, caps: PlatformCapabilities): string | undefined {
  if (caps.modifierStyle === "mac") return command.mac;
  if (caps.os === "windows") return command.windows ?? command.other ?? command.mac;
  return command.other ?? command.windows ?? command.mac;
}

export function actions(ids: string[]) {
  const caps = capabilities();
  return ids.flatMap((id, index) => {
    if (id === "quick-look" && !caps.supportsQuickLook) return [];
    if (id === "contents" && !caps.supportsPackageContents) return [];
    const command = commands[id];
    if (!command) return [];
    let label = command.label;
    if (id === "reveal") label = `Show in ${caps.fileManagerName}`;
    else if (id === "trash") label = `Move to ${caps.trashName}`;
    return [{
      id,
      label,
      shortcut: !index
        ? "enter"
        : id === "reveal" || id === "open" || id === "link"
          ? "mod+enter"
          : commandShortcut(command, caps),
    }];
  });
}
