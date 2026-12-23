export const size = { width: 628, height: 376 };
export const glass = { borderRadius: 24, borderCurve: "continuous", glassEffect: "regular" } as const;
const rowBase = "flex-row items-center rounded-[12px] px-3 focus:bg-accent active:bg-keycap";
export const row = `h-[46px] ${rowBase}`;
export const compactRow = `h-[41px] ${rowBase}`;
export const actionRow = "h-[34px] flex-row items-center rounded-[9px] px-2.5 focus:bg-accent active:bg-keycap";
export const searchBar = "h-[60px] flex-row items-center gap-3 px-[21px] border-b border-border";
export const searchText = "flex-1 h-full text-[19px] text-foreground placeholder:text-muted-foreground caret-primary";
