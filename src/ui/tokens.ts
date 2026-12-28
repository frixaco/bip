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
export const SEARCH_HEIGHT = 54;
export const LENS_HEIGHT = 38;
export const searchBar = "h-[54px] flex-row items-center gap-2.5 pl-4 pr-12 border-b border-divider";
export const searchText = "flex-1 h-full text-[16px] text-foreground placeholder:text-muted-foreground";
export const sectionHeader = "h-6 justify-center px-2.5 text-[11px] font-medium text-muted-foreground";
export const cardSurface = "rounded-[13px] bg-card border border-divider";
export const popoverSurface = "rounded-[14px] bg-popover border border-border overflow-hidden";
export const tooltipSurface = "rounded-[8px] bg-popover border border-border px-2.5 py-1.5";
export const dialogSurface = "rounded-[18px] bg-popover border border-border overflow-hidden";
export const pill = "rounded-full bg-secondary border border-divider px-2.5 py-1 flex-row items-center gap-1.5";
export const chip = "rounded-[6px] bg-secondary border border-divider px-2 py-0.5 flex-row items-center gap-1";
export const lensBar = "h-[38px] flex-row items-center gap-1 px-3 border-b border-divider";
export const lensActive = "h-[26px] px-2.5 rounded-[8px] flex-row items-center gap-1.5 bg-accent border border-border";
export const lensIdle = "h-[26px] px-2.5 rounded-[8px] flex-row items-center gap-1.5 border border-transparent hover:bg-secondary focus-visible:bg-secondary";
export const dividerLine = "h-px bg-divider";
export const iconButton = "size-7 rounded-[8px] items-center justify-center hover:bg-secondary focus-visible:bg-accent disabled:opacity-50";
export const controlBase = "flex-row items-center h-7 px-2.5 rounded-[8px] border border-border focus-visible:bg-accent hover:bg-secondary disabled:opacity-50";
export const inputBase = "h-7 rounded-[8px] bg-input px-2.5 text-[12px] text-foreground placeholder:text-muted-foreground border border-border";
export const hudPill = "rounded-full bg-popover border border-border px-3 py-1.5 flex-row items-center gap-2";
