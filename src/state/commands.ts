export const commands: Record<string, { label: string; mac?: string }> = {
  open: { label: "Open" },
  reveal: { label: "Show in Finder" },
  name: { label: "Copy Name", mac: "ctrl+mod+c" },
  path: { label: "Copy Path", mac: "alt+mod+c" },
  bundle: { label: "Copy Bundle ID" },
  favorite: { label: "Add to Favorites", mac: "mod+f" },
  unfavorite: { label: "Remove from Favorites", mac: "mod+f" },
  copy: { label: "Copy Answer" },
  equation: { label: "Copy Question and Answer", mac: "alt+shift+mod+c" },
  use: { label: "Use Answer in Search" },
  link: { label: "Copy Link" },
  quit: { label: "Quit Bip" },
};

export function actions(ids: string[]) {
  return ids.map((id, index) => ({
    id,
    label: commands[id].label,
    shortcut: !index ? "enter" : id === "reveal" || id === "open" || id === "link" ? "mod+enter" : commands[id].mac,
  }));
}
