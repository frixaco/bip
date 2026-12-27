import { capabilities } from "./profile";

type CommandSpec = {
  label: string;
  shortcut?: string;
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
  assign: { label: "Set Hotkey or Alias", shortcut: "shift+mod+," },
  deeplink: { label: "Copy Bip Link" },
  exclude: { label: "Hide from Search", shortcut: "shift+mod+d" },
  forget: { label: "Reset Ranking" },
  hide: { label: "Hide App", shortcut: "shift+mod+h" },
  "quit-app": { label: "Quit App", shortcut: "ctrl+shift+q" },
  "force-quit": { label: "Force Quit App", shortcut: "ctrl+alt+shift+q" },
  "restart-app": { label: "Restart App", shortcut: "mod+r" },
  contents: { label: "Show Package Contents", shortcut: "alt+mod+i" },
  uninstall: { label: "Uninstall…" },
  info: { label: "Get Info", shortcut: "shift+mod+i" },
  "open-with": { label: "Open With…", shortcut: "alt+mod+o" },
  "copy-file": { label: "Copy File", shortcut: "shift+mod+c" },
  "paste-file": { label: "Paste File", shortcut: "shift+mod+v" },
  share: { label: "Share…" },
  "save-link": { label: "Save as Quicklink…" },
  "edit-link": { label: "Edit Quicklink…", shortcut: "mod+e" },
  "duplicate-link": { label: "Duplicate Quicklink…", shortcut: "mod+d" },
  "delete-link": { label: "Delete Quicklink…", shortcut: "ctrl+x" },
  fill: { label: "Enter Query" },
  "move-up": { label: "Move Favorite Up", shortcut: "shift+mod+up" },
  "move-down": { label: "Move Favorite Down", shortcut: "shift+mod+down" },
  "quick-look": { label: "Quick Look", shortcut: "mod+y" },
  duplicate: { label: "Duplicate", shortcut: "mod+d" },
  terminal: { label: "Open in Terminal" },
  hidden: { label: "Show Hidden Files", shortcut: "shift+mod+." },
  trash: { label: "Move to Trash", shortcut: "ctrl+x" },
  edit: { label: "Edit Script", shortcut: "mod+e" },
  open: { label: "Open" },
  reveal: { label: "Show in Finder" },
  name: { label: "Copy Name", shortcut: "shift+mod+n" },
  path: { label: "Copy Path", shortcut: "alt+mod+c" },
  bundle: { label: "Copy Bundle ID", shortcut: "shift+mod+c" },
  favorite: { label: "Add to Favorites", shortcut: "mod+f" },
  unfavorite: { label: "Remove from Favorites", shortcut: "mod+f" },
  copy: { label: "Copy Answer" },
  paste: { label: "Paste Answer", shortcut: "mod+enter" },
  history: { label: "Calculator History" },
  rates: { label: "Refresh Rates" },
  unformatted: { label: "Copy Unformatted", shortcut: "alt+mod+c" },
  swap: { label: "Swap Units" },
  equation: { label: "Copy Equation", shortcut: "alt+shift+mod+c" },
  use: { label: "Use Answer in Search" },
  link: { label: "Copy Link" },
  quit: { label: "Quit Bip" },
};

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
          : command.shortcut,
    }];
  });
}
