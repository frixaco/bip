import { Image, Scroll, Text, View, computed, linkedSignal, resource } from "nsh";
import { Button } from "nsh/base";
import { Bip, type ResultRow } from "bip-native";
import { capabilities } from "../state/profile";
import { Control, Icon, type IconName } from "../ui";
import { TextPreview, type FileExcerpt } from "../ui/TextPreview";
import { cardSurface, dividerLine } from "../ui/tokens";
import { fileSize, resolveScriptIcon } from "./fileUtils";

export const PREVIEW_WIDTH = 270; // 36% of 748px (leaves 64% = 478px for wide results list)

type Details = { icon?: string; content?: FileExcerpt; kind: string; size?: number; created?: string; modified?: string };

const commandIcons: Record<string, IconName> = {
  "files.search": "folder", "clipboard.history": "clipboard", "web.search": "globe", "calc.history": "calculator",
  "cleaning.start": "lock", widgets: "grid", links: "link", hotkeys: "keyboard", extensions: "puzzle",
  mixer: "volume", emoji: "sparkles", switcher: "grid", quit: "power",
};
const kindIcons: Record<string, IconName> = {
  Application: "grid", "System Settings": "gear", "System Action": "power", Script: "terminal",
  Quicklink: "link", Extension: "puzzle", Error: "alert", Command: "gear",
};

export function RowIcon(p: { id: string; kind: string; group: string; icon?: string | null }) {
  const scriptSpec = () => p.group !== "Files" ? resolveScriptIcon(p.icon) : null;
  const fallback = () => p.id.endsWith(".settings") ? "gear" : p.id.startsWith("keep-awake") ? "coffee"
    : commandIcons[p.id] ?? kindIcons[p.kind] ?? "search";
  const image = resource(
    () => {
      if (p.kind === "Application" || p.kind === "System Settings") return p.id;
      const spec = scriptSpec();
      if (spec?.kind === "image" && !spec.src.startsWith("data:")) return p.id;
      return null;
    },
    id => Bip.icon(id),
  );
  const failedImage = linkedSignal(() => { p.id; p.icon; return false; });
  return (
    <>
      <If when={p.group !== "Files" && !scriptSpec()}>
        <If when={!failedImage() && image.state() === "ready" ? image() : null} else={
          <Icon name={fallback()} size={15} tone={p.id === "error" ? "destructive" : "secondary"} />
        }>
          {src => <Image src={src()} class="size-5" onError={() => failedImage.set(true)} />}
        </If>
      </If>
      <If when={p.group === "Files"}>
        <Icon
          testID={`file-icon-${p.id}`}
          accessibilityLabel={p.kind === "Folder" ? "Folder icon" : "File icon"}
          name={p.kind === "Folder" ? "folder" : "file"}
          size={15}
          tone="secondary"
        />
      </If>
      <If when={scriptSpec()}>
        {spec => {
          const value = spec();
          if (value.kind === "emoji") {
            return <Text testID={`script-icon-emoji-${p.id}`} accessibilityLabel={`Emoji icon ${value.text}`} class="w-5 text-center text-[15px]">{value.text}</Text>;
          }
          if (value.kind === "image") {
            const resolvedSrc = () => value.src.startsWith("data:") ? value.src : (image.state() === "ready" ? image() : null);
            return (
              <If
                when={!failedImage() ? resolvedSrc() : null}
                else={<Icon testID={`script-icon-fallback-${p.id}`} accessibilityLabel="Fallback script icon" name="terminal" size={15} tone="secondary" />}
              >
                {src => (
                  <Image
                    testID={`script-icon-image-${p.id}`}
                    accessibilityLabel={`Script image ${p.id}`}
                    src={src()}
                    class="size-5 rounded-[4px]"
                    style={{ objectFit: "contain" }}
                    onError={() => failedImage.set(true)}
                  />
                )}
              </If>
            );
          }
          return <Icon testID={`script-icon-name-${p.id}`} accessibilityLabel={`Script icon ${value.name}`} name={value.name} size={15} tone="secondary" />;
        }}
      </If>
    </>
  );
}

export function FilePreview(p: { row: ResultRow; query: string; hidden: boolean; top: number; quickLook: () => void }) {
  const info = resource(
    () => ({ id: p.row.id, query: p.query, hidden: p.hidden }),
    async key => await Bip.preview(key.id, key.query, key.hidden) as Details,
  );
  const data = () => info.state() === "ready" ? info() : undefined;
  const kindLabel = computed(() => {
    const file = data();
    if (!file) return p.row.kind;
    return !file.kind || file.kind === p.row.kind ? p.row.kind : `${file.kind.toUpperCase()} file`;
  });
  const parentDir = () => {
    const idx = Math.max(p.row.target.lastIndexOf("/"), p.row.target.lastIndexOf("\\"));
    return idx > 0 ? p.row.target.slice(0, idx) : "/";
  };
  return (
    <View
      testID="file-preview"
      role="region"
      accessibilityLabel="File preview"
      style={{ top: p.top, width: PREVIEW_WIDTH }}
      class="absolute right-0 bottom-0 p-3.5 pb-12 border-l border-divider gap-2.5"
    >
      <View class={`flex-1 ${cardSurface} p-3 overflow-hidden justify-center gap-2`}>
        <If when={data()?.content} else={
          <View class="items-center gap-2">
            <If when={data()?.icon} else={<Icon name={p.row.kind === "Folder" ? "folder" : "file"} size={28} tone="muted" />}>
              {src => <Image src={src()} class="size-10" />}
            </If>
            <If when={info.loading()}><Text class="text-[11px] text-muted-foreground">Loading preview…</Text></If>
            <Text style={{ numberOfLines: 2, textOverflow: "ellipsis-middle" }}
              class="text-[13px] font-medium text-foreground text-center">{p.row.label}</Text>
          </View>
        }>
          {content => (
            <Scroll class="flex-1" accessibilityLabel="File contents">
              <TextPreview text={content().text} path={p.row.target} truncated={content().truncated} />
            </Scroll>
          )}
        </If>
        <View class={data()?.content ? "flex-row items-center gap-2 pt-2 border-t border-divider" : "gap-2"}>
          <Text style={{ userSelect: "text", numberOfLines: 1, textOverflow: "ellipsis-middle" }}
            class={`text-[11px] text-muted-foreground ${data()?.content ? "flex-1" : "text-center"}`}>{parentDir()}</Text>
          <If when={fileSize(data()?.size)}>
            {sz => <Text class="text-[11px] tabular-nums text-center text-muted-foreground">{sz()}</Text>}
          </If>
        </View>
        <If when={info.error()}>
          <Text class="text-[11px] text-destructive line-clamp-2 text-center">Preview unavailable</Text>
          <Control id="retry-preview" label="Try Again" press={() => info.refetch()} />
        </If>
      </View>
      <View class="gap-1.5">
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-[12px] text-muted-foreground">Kind</Text>
          <Text class="max-w-[168px] text-[12px] text-foreground line-clamp-1" style={{ userSelect: "text" }}>
            {kindLabel()}
          </Text>
        </View>
        <If when={data()?.modified}>
          {modified => (
            <>
              <View class={dividerLine} />
              <View class="flex-row items-center justify-between gap-2">
                <Text class="text-[12px] text-muted-foreground">Modified</Text>
                <Text class="max-w-[168px] text-[12px] tabular-nums text-foreground line-clamp-1" style={{ userSelect: "text" }}>
                  {modified()}
                </Text>
              </View>
            </>
          )}
        </If>
      </View>
      <If when={capabilities().supportsQuickLook}>
        <Button
          testID="file-quick-look"
          accessibilityLabel="Quick Look"
          onPress={p.quickLook}
          class="h-8 rounded-[8px] border border-border bg-secondary hover:bg-accent focus-visible:bg-accent flex-row items-center justify-center gap-1.5"
        >
          <Icon name="eye" size={14} tone="foreground" />
          <Text class="text-[12px] font-medium text-foreground">Quick Look</Text>
        </Button>
      </If>
    </View>
  );
}
