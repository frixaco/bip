import { Text, View, signal, type InputRef, type JSX } from "nsh";
import { Button, Dialog, Input, Popover, Select, Slider, Switch, Tooltip, type Placement, type SelectItem } from "nsh/base";
import { capabilities } from "../state/profile";
import { frosted } from "./glass";
import { Icon, type IconName, type IconTone } from "./Icons";
import {
  chip,
  controlBase,
  dialogSurface,
  dividerLine,
  hudPill,
  iconButton,
  inputBase,
  lensActive,
  lensBar,
  lensIdle,
  popoverSurface,
  tooltipSurface,
} from "./tokens";

export function Control(p: {
  id: string;
  label: string;
  subject?: string;
  press: () => void;
  selected?: boolean;
  disabled?: boolean;
  wide?: boolean;
}) {
  return (
    <Button
      testID={p.id}
      accessibilityLabel={p.subject ? `${p.label} ${p.subject}` : p.label}
      onPress={p.press}
      disabled={p.disabled}
      selected={p.selected}
      class={`${controlBase} ${p.wide ? "justify-start" : "justify-center"} ${p.selected ? "bg-accent" : "bg-background"}`}
    >
      <Text class="text-[12px] line-clamp-1 text-foreground">{p.label}</Text>
    </Button>
  );
}

export function Field(p: {
  id: string;
  label: string;
  value: string;
  set: (value: string) => void;
  submit?: () => void;
  focus?: boolean;
  example?: string;
  inputRef?: (input: InputRef) => void;
  invalid?: boolean;
}) {
  const input = (
    <Input
      testID={p.id}
      accessibilityLabel={p.label}
      placeholder={p.example ?? p.label}
      autoFocus={p.focus}
      ref={ref => p.inputRef?.(ref)}
      accessibilityState={{ invalid: p.invalid }}
      value={p.value}
      onChange={e => p.set(e.value)}
      onSubmit={() => p.submit?.()}
      class={`${p.example == null ? "flex-1" : ""} ${inputBase} ${p.invalid ? "border-destructive" : ""}`}
    />
  );
  if (p.example == null) return input;
  return (
    <View class="flex-1 gap-1">
      <Text class="text-[11px] text-muted-foreground">{p.label}</Text>
      {input}
    </View>
  );
}

export function ConfigGear(p: {
  id?: string;
  path: string;
  press?: () => void;
  delay?: number;
}) {
  const hint = () => `Can be configured in ${p.path}`;
  const testId = () => p.id ?? `config-gear-${p.path.replace(/[^a-zA-Z0-9_-]+/g, "-")}`;
  return (
    <Button
      testID={testId()}
      accessibilityLabel={hint()}
      accessibilityHint={hint()}
      onPress={p.press}
      tooltip={
        <Tooltip placement="top" delay={p.delay ?? 250} style={frosted()} class={tooltipSurface}>
          <Text class="text-[11px] text-popover-foreground">{hint()}</Text>
        </Tooltip>
      }
      class="size-6 rounded-[6px] items-center justify-center hover:bg-secondary focus-visible:bg-accent"
    >
      <Icon name="gear" size={13} tone="muted" />
    </Button>
  );
}

export function Option(p: {
  title: string;
  path?: boolean;
  note?: string;
  configPath?: string;
  last?: boolean;
  children?: JSX.Element;
}) {
  return (
    <View class={`flex-row items-center min-h-11 gap-2 py-2 ${p.last ? "" : "border-b border-divider"}`}>
      <View class="flex-1 gap-0.5">
        <View class="flex-row items-center gap-1.5">
          <Text
            class="text-[13px] text-foreground"
            style={p.path ? { numberOfLines: 1, textOverflow: "ellipsis-middle" } : undefined}
          >
            {p.title}
          </Text>
          <If when={p.configPath}>{path => <ConfigGear path={path()} />}</If>
        </View>
        <If when={p.note}><Text class="text-[11px] text-muted-foreground">{p.note}</Text></If>
      </View>
      {p.children}
    </View>
  );
}

export function Toggle(p: {
  id: string;
  label: string;
  checked: boolean;
  set: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <Switch
      testID={p.id}
      accessibilityLabel={p.label}
      checked={p.checked}
      disabled={p.disabled}
      onChange={e => p.set(e.checked)}
      trackClass="w-9 h-5 p-0.5 rounded-full flex-row items-center border border-border bg-keycap checked:bg-primary checked:border-primary checked:justify-end focus-visible:border-ring disabled:opacity-50"
      thumbClass="size-3.5 rounded-full bg-secondary-foreground checked:bg-primary-foreground"
    />
  );
}

export function Choices(p: {
  id: string;
  options: Record<string, string>;
  value: string;
  set: (key: string) => void;
}) {
  return (
    <View class="flex-row items-center gap-0.5 p-0.5 rounded-[9px] bg-secondary border border-divider">
      <Each of={Object.keys(p.options)}>
        {key => (
          <Button
            testID={`${p.id}-${key()}`}
            accessibilityLabel={p.options[key()]}
            onPress={() => p.set(key())}
            selected={p.value === key()}
            class={`h-6 px-2.5 rounded-[7px] items-center justify-center focus-visible:bg-accent ${p.value === key() ? "bg-popover border border-border" : "border border-transparent hover:bg-accent/50"}`}
          >
            <Text class={`text-[12px] line-clamp-1 ${p.value === key() ? "text-foreground font-medium" : "text-secondary-foreground"}`}>
              {p.options[key()]}
            </Text>
          </Button>
        )}
      </Each>
    </View>
  );
}

export function Chip(p: {
  id?: string;
  label: string;
  icon?: IconName;
  tone?: "default" | "primary" | "destructive" | "muted";
  selected?: boolean;
  disabled?: boolean;
  compact?: boolean;
  press?: () => void;
  accessibilityLabel?: string;
}) {
  const toneClass = () => {
    if (p.selected) return "bg-accent border-border";
    switch (p.tone) {
      case "primary": return "bg-primary-soft border-primary-border";
      case "destructive": return "bg-secondary border-destructive";
      case "muted": return "bg-muted border-divider";
      default: return "bg-secondary border-divider";
    }
  };
  const textClass = () => {
    switch (p.tone) {
      case "primary": return "text-primary";
      case "destructive": return "text-destructive";
      case "muted": return "text-muted-foreground";
      default: return "text-foreground";
    }
  };
  const iconTone = (): IconTone => {
    switch (p.tone) {
      case "primary": return "primary";
      case "destructive": return "destructive";
      case "muted": return "muted";
      default: return "secondary";
    }
  };
  const content = (
    <>
      <If when={p.icon}>{name => <Icon name={name()} size={12} tone={iconTone()} />}</If>
      <Text class={`text-[11px] line-clamp-1 ${textClass()}`}>{p.label}</Text>
    </>
  );
  if (p.press) {
    return (
      <Button
        testID={p.id}
        accessibilityLabel={p.accessibilityLabel ?? p.label}
        onPress={p.press}
        selected={p.selected}
        disabled={p.disabled}
        class={`${chip} ${p.compact ? "px-1.5" : ""} ${toneClass()} hover:bg-accent focus-visible:bg-accent disabled:opacity-50`}
      >
        {content}
      </Button>
    );
  }
  return (
    <View testID={p.id} accessibilityLabel={p.accessibilityLabel ?? p.label} class={`${chip} ${p.compact ? "px-1.5" : ""} ${toneClass()}`}>
      {content}
    </View>
  );
}

export function IconButton(p: {
  id: string;
  icon: IconName;
  label: string;
  press: () => void;
  size?: number;
  tone?: IconTone;
  tooltipPlacement?: Placement;
  selected?: boolean;
  disabled?: boolean;
  class?: string;
}) {
  return (
    <Button
      testID={p.id}
      accessibilityLabel={p.label}
      onPress={p.press}
      selected={p.selected}
      disabled={p.disabled}
      tooltip={
        <Tooltip placement={p.tooltipPlacement ?? "top"} delay={500} style={frosted()} class={tooltipSurface}>
          <Text class="text-[11px] text-popover-foreground line-clamp-2 max-w-[260px]">{p.label}</Text>
        </Tooltip>
      }
      class={`${iconButton} ${p.selected ? "bg-accent" : ""} ${p.class ?? ""}`}
    >
      <Icon name={p.icon} size={p.size ?? 15} tone={p.tone ?? (p.selected ? "foreground" : "secondary")} />
    </Button>
  );
}

export type DropdownOption = {
  value: string;
  label: string;
  disabled?: boolean;
  group?: string;
};

export function Dropdown(p: {
  id: string;
  label: string;
  options: DropdownOption[];
  value: string | null;
  set: (value: string) => void;
  placeholder?: string;
  disabled?: boolean;
  searchable?: boolean;
  class?: string;
}) {
  const items = (): SelectItem[] =>
    p.options.map(option => ({
      value: option.value,
      title: option.label,
      disabled: option.disabled,
      group: option.group,
    }));
  const currentLabel = () => p.options.find(option => option.value === p.value)?.label ?? p.placeholder ?? "Select…";
  return (
    <Select
      testID={p.id}
      accessibilityLabel={p.label}
      items={items()}
      value={p.value}
      disabled={p.disabled}
      searchable={p.searchable}
      placeholder={p.placeholder}
      cover={false}
      offset={4}
      onChange={e => { if (e.value != null) p.set(e.value); }}
      popupStyle={frosted()}
      popupClass={`${popoverSurface} p-1`}
      listClass="max-h-[256px]"
      itemClass="group h-8 px-2.5 rounded-[7px] flex-row items-center justify-between gap-2 focus:bg-accent selected:bg-primary-soft disabled:opacity-40"
      trigger={
        <View
          class={`h-7 px-2.5 rounded-[8px] border border-border bg-secondary hover:bg-accent flex-row items-center justify-between gap-2 ${p.class ?? ""}`}
        >
          <Text class={`shrink text-[12px] line-clamp-1 ${p.value != null ? "text-foreground" : "text-muted-foreground"}`}>
            {currentLabel()}
          </Text>
          <Icon name="chevron-down" size={13} tone="muted" />
        </View>
      }
      renderItem={entry => (
        <View class="flex-1 flex-row items-center justify-between gap-2">
          <Text class="flex-1 text-[12px] text-popover-foreground line-clamp-1">{entry.title}</Text>
          <View class="opacity-0 group-selected:opacity-100">
            <Icon name="check" size={13} tone="foreground" />
          </View>
        </View>
      )}
    />
  );
}

export function VolumeSlider(p: {
  id: string;
  label: string;
  value: number;
  set: (value: number) => void;
  onEnd?: (value: number) => void;
  min?: number;
  max?: number;
  step?: number;
  disabled?: boolean;
  muted?: boolean;
  showValue?: boolean;
}) {
  const min = () => p.min ?? 0;
  const max = () => p.max ?? 200;
  const safeValue = () =>
    Number.isFinite(p.value) ? Math.max(min(), Math.min(max(), p.value)) : min();
  const boosted = () => !p.muted && safeValue() > 100;
  const showNotch = () => max() > 100 && min() < 100;
  const notchPercent = (): `${number}%` => `${((100 - min()) / (max() - min())) * 100}%`;
  const rangeClass = () =>
    p.muted
      ? "rounded-full bg-muted-foreground"
      : boosted()
        ? "rounded-full bg-primary"
        : "rounded-full bg-foreground";
  const thumbClass = () =>
    boosted()
      ? "size-3.5 rounded-full border bg-primary border-primary focus-visible:scale-110"
      : p.muted
        ? "size-3.5 rounded-full border bg-muted-foreground border-border focus-visible:scale-110"
        : "size-3.5 rounded-full border bg-foreground border-background focus-visible:scale-110";
  return (
    <View class="flex-1 flex-row items-center gap-2.5">
      <View accessibilityLabel={`${p.label} track`} class="flex-1 justify-center">
        <If when={showNotch()}>
          <View
            testID={`${p.id}-notch`}
            accessibilityLabel={`${p.label} 100% mark`}
            style={{ position: "absolute", left: notchPercent(), marginLeft: -0.5, top: "50%", marginTop: -5, width: 1, height: 10 }}
            class="bg-border"
          />
        </If>
        <Slider
          testID={p.id}
          accessibilityLabel={p.label}
          value={safeValue()}
          min={min()}
          max={max()}
          step={p.step ?? 1}
          disabled={p.disabled}
          onChange={e => p.set(Array.isArray(e.value) ? e.value[0] : e.value)}
          onChangeEnd={p.onEnd ? e => p.onEnd!(Array.isArray(e.value) ? e.value[0] : e.value) : undefined}
          class="flex-1"
          trackClass="h-5 justify-center"
          indicatorClass="h-1.5 rounded-full bg-keycap"
          rangeClass={rangeClass()}
          thumbClass={thumbClass()}
        />
      </View>
      <If when={p.showValue !== false}>
        <Text
          testID={`${p.id}-value`}
          accessibilityLabel={`${p.label} value`}
          class={`w-9 text-right text-[11px] font-medium tabular-nums ${p.muted ? "text-muted-foreground" : boosted() ? "text-foreground" : "text-secondary-foreground"}`}
        >
          {`${Math.round(safeValue())}%`}
        </Text>
      </If>
    </View>
  );
}

export type LensId = "all" | "clipboard" | "mixer" | "files" | "servers";

export const LENSES: readonly { id: LensId; label: string; icon: IconName }[] = [
  { id: "all", label: "All", icon: "grid" },
  { id: "clipboard", label: "Clipboard", icon: "clipboard" },
  { id: "mixer", label: "Mixer", icon: "volume" },
  { id: "files", label: "Files", icon: "folder" },
  { id: "servers", label: "Servers", icon: "server" },
] as const;

export function LensStrip(p: {
  id?: string;
  active: LensId;
  select: (lens: LensId) => void;
}) {
  return (
    <View testID={p.id ?? "lens-strip"} role="tablist" accessibilityLabel="Palette lenses" class={lensBar}>
      <Each of={LENSES}>
        {lens => {
          const active = () => p.active === lens().id;
          return (
            <Button
              testID={`lens-${lens().id}`}
              role="tab"
              accessibilityLabel={lens().label}
              selected={active()}
              onPress={() => p.select(lens().id)}
              class={active() ? lensActive : lensIdle}
            >
              <Icon name={lens().icon} size={13} tone={active() ? "foreground" : "muted"} />
              <Text class={`text-[12px] ${active() ? "text-foreground font-medium" : "text-secondary-foreground"}`}>
                {lens().label}
              </Text>
            </Button>
          );
        }}
      </Each>
    </View>
  );
}

export type ShortcutHint = { label: string; keys: string };

export const DEFAULT_SHORTCUTS: readonly ShortcutHint[] = [
  { label: "Run primary action", keys: "↵" },
  { label: "Secondary action", keys: "⌘↵" },
  { label: "Actions menu", keys: "⌘K" },
  { label: "Switch lens", keys: "Tab" },
  { label: "Quick Look", keys: "⌘Y" },
  { label: "Settings", keys: "⌘," },
  { label: "Close / Back", keys: "Esc" },
] as const;

export function formatShortcutHint(keys: string): string {
  if (capabilities().modifierStyle === "mac") return keys;
  const translated = keys
    .replace(/⌃⌘/g, "Ctrl+Alt+")
    .replace(/⌘⌃/g, "Ctrl+Alt+")
    .replace(/⇧/g, "Shift+")
    .replace(/⌥/g, "Alt+")
    .replace(/⌃/g, "Ctrl+")
    .replace(/⌘/g, "Ctrl+")
    .replace(/\bReturn\b/g, "Enter");
  const parts = translated.split("+");
  if (parts.length <= 1) return translated;
  const key = parts.pop()!;
  const seen = new Set<string>();
  const mods: string[] = [];
  for (const mod of parts) {
    if (!mod) continue;
    const lower = mod.toLowerCase();
    if (!seen.has(lower)) {
      seen.add(lower);
      mods.push(mod);
    }
  }
  return mods.length ? `${mods.join("+")}+${key}` : key;
}

export function ShortcutsPopover(p: {
  id?: string;
  title?: string;
  shortcuts?: readonly ShortcutHint[];
  close?: () => void;
}) {
  const list = () => {
    const raw = p.shortcuts ?? DEFAULT_SHORTCUTS;
    if (capabilities().supportsQuickLook) return raw;
    return raw.filter(item => item.label !== "Quick Look");
  };
  return (
    <View testID={p.id ?? "shortcuts-popover"} role="region" accessibilityLabel={p.title ?? "Keyboard Shortcuts"} class="gap-2">
      <View class="flex-row items-center justify-between gap-2">
        <Text class="text-[12px] font-medium text-popover-foreground">{p.title ?? "Keyboard Shortcuts"}</Text>
        <If when={p.close}>
          {close => <IconButton id="shortcuts-close" icon="x" label="Close shortcuts" size={12} press={close()} class="size-5" />}
        </If>
      </View>
      <View class={dividerLine} />
      <View class="gap-1.5">
        <Each of={list()}>
          {item => (
            <View class="flex-row items-center justify-between gap-3">
              <Text class="text-[12px] text-secondary-foreground">{item().label}</Text>
              <View class="px-1.5 py-0.5 rounded-[5px] bg-keycap border border-divider">
                <Text class="text-[11px] font-medium text-foreground">{formatShortcutHint(item().keys)}</Text>
              </View>
            </View>
          )}
        </Each>
      </View>
    </View>
  );
}

export function HelpButton(p: {
  id?: string;
  shortcuts?: readonly ShortcutHint[];
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const internalOpen = signal(false);
  const isOpen = () => (p.open !== undefined ? p.open : internalOpen());
  const setOpen = (next: boolean) => {
    if (p.open === undefined) internalOpen.set(next);
    p.onOpenChange?.(next);
  };
  return (
    <Popover
      open={isOpen()}
      onOpenChange={e => setOpen(e.open)}
      placement="top"
      align="end"
      offset={8}
      popupStyle={frosted()}
      popupClass={`w-[248px] ${popoverSurface} p-3`}
      trigger={
        <Button
          testID={p.id ?? "help-button"}
          accessibilityLabel="Keyboard shortcuts"
          expanded={isOpen()}
          hasPopup
          class="size-7 rounded-full border border-divider bg-secondary hover:bg-accent focus-visible:bg-accent items-center justify-center"
        >
          <Icon name="help" size={14} tone={isOpen() ? "foreground" : "muted"} />
        </Button>
      }
    >
      <ShortcutsPopover shortcuts={p.shortcuts} close={() => setOpen(false)} />
    </Popover>
  );
}

export function DialogBox(p: {
  id?: string;
  open: boolean;
  title: string;
  description?: string;
  destructive?: boolean;
  onClose: () => void;
  actions?: JSX.Element;
  children?: JSX.Element;
}) {
  return (
    <Dialog
      testID={p.id ?? "dialog-box"}
      open={p.open}
      accessibilityLabel={p.title}
      accessibilityDescription={p.description}
      role={p.destructive ? "alertdialog" : "dialog"}
      closeOnEscape
      closeOnBackdropPress
      onOpenChange={e => { if (!e.open) p.onClose(); }}
      backdropClass="bg-blackout/45"
      class={`m-auto w-[380px] ${dialogSurface} p-4 gap-3`}
    >
      <View class="flex-row items-center gap-2">
        <If when={p.destructive}><Icon name="alert" size={16} tone="destructive" /></If>
        <Text class="flex-1 text-[14px] font-medium text-popover-foreground">{p.title}</Text>
      </View>
      <If when={p.description}>
        <Text class="text-[12px] text-secondary-foreground">{p.description}</Text>
      </If>
      <If when={p.children}>{p.children}</If>
      <If when={p.actions}>
        <View class="flex-row items-center justify-end gap-2 pt-1">{p.actions}</View>
      </If>
    </Dialog>
  );
}

export function HudPill(p: {
  id?: string;
  message: string;
  icon?: IconName;
  tone?: "default" | "primary" | "destructive";
}) {
  const iconTone = (): IconTone =>
    p.tone === "destructive" ? "destructive" : p.tone === "primary" ? "primary" : "foreground";
  const textClass = () =>
    p.tone === "destructive" ? "text-destructive" : p.tone === "primary" ? "text-primary" : "text-popover-foreground";
  return (
    <View testID={p.id ?? "hud-pill"} role="status" style={frosted()} class={hudPill}>
      <If when={p.icon}>{name => <Icon name={name()} size={14} tone={iconTone()} />}</If>
      <Text class={`shrink line-clamp-1 text-[12px] font-medium ${textClass()}`}>{p.message}</Text>
    </View>
  );
}

export function Toast(p: {
  id?: string;
  message: string;
  icon?: IconName;
  tone?: "default" | "primary" | "destructive";
  actionLabel?: string;
  onAction?: () => void;
  onDismiss?: () => void;
}) {
  const iconTone = (): IconTone =>
    p.tone === "destructive" ? "destructive" : p.tone === "primary" ? "primary" : "secondary";
  const textClass = () =>
    p.tone === "destructive" ? "text-destructive" : "text-popover-foreground";
  return (
    <View
      testID={p.id ?? "toast"}
      role={p.tone === "destructive" ? "alert" : "status"}
      style={frosted()}
      class="flex-row items-center gap-2 rounded-[12px] px-3 py-2"
    >
      <If when={p.icon}>{name => <Icon name={name()} size={14} tone={iconTone()} />}</If>
      <Text class={`flex-1 text-[12px] ${textClass()}`}>{p.message}</Text>
      <If when={p.actionLabel && p.onAction}>
        <Control id={`${p.id ?? "toast"}-action`} label={p.actionLabel!} press={p.onAction!} />
      </If>
      <If when={p.onDismiss}>
        {dismiss => (
          <IconButton
            id={`${p.id ?? "toast"}-dismiss`}
            icon="x"
            label="Dismiss notification"
            size={12}
            tone="muted"
            press={dismiss()}
            class="size-5"
          />
        )}
      </If>
    </View>
  );
}
