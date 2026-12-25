export const size = { width: 748, height: 476 };
export const settingsSize = { width: 920, height: 600 };
export const islandWidth = 620;

export const radius = {
  palette: 22,
  settings: 18,
  island: 28,
  popover: 14,
  card: 13,
  row: 9,
  control: 8,
  chip: 6,
} as const;

const rowBase = "flex-row items-center px-2.5 rounded-[9px]";
export const row = `h-10 ${rowBase} focus:bg-accent`;
export const compactRow = `h-[34px] ${rowBase} focus:bg-accent`;
export const unfocusedRow = `h-[34px] ${rowBase}`;
export const actionRow = "h-[34px] flex-row items-center px-2.5 rounded-[8px] focus:bg-accent";
export const searchBar = "h-[54px] flex-row items-center gap-2.5 px-4 border-b border-divider";
export const searchText = "flex-1 h-full text-[16px] text-foreground placeholder:text-muted-foreground";
export const sectionHeader = "h-6 justify-center px-2.5 text-[11px] font-medium text-muted-foreground";
export const cardSurface = "rounded-[13px] bg-card border border-divider";
