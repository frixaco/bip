import { Image, Scroll, Text, View, resource, signal } from "nsh";
import { Bip } from "bip-native";
import { Control, HelpButton, Icon } from "../../ui";
import { TextPreview, type FileExcerpt } from "../../ui/TextPreview";
import { cardSurface } from "../../ui/tokens";
import {
  CLIPBOARD_SHORTCUTS,
  formatCopied,
  formatMeta,
  hexColor,
  sourceMeta,
  type Entry,
} from "./types";

export function ClipboardPreview(p: {
  entry: Entry;
  onRun: (action: string, id?: number) => void;
  onActions: () => void;
}) {
  const failed = signal<number | null>(null);
  const file = resource(
    () => p.entry.kind === "files" && p.entry.files.length === 1 && !p.entry.missing ? p.entry.id : null,
    async id => await Bip.clipboard("file-preview", id, "", "") as FileExcerpt | null,
  );
  const excerpt = () => file.state() === "ready" ? file() : null;
  function contents() {
    const { files, preview } = p.entry;
    if (files.length) return files.join("\n");
    if (preview.trim()) return preview;
    return `Whitespace · ${preview.length} ${preview.length === 1 ? "character" : "characters"}`;
  }

  return (
    <View testID="history-preview" role="region" accessibilityLabel="Clipboard preview" class="flex-1 p-3.5 gap-3">
      <If when={p.entry.missing}>
        <View class="flex-row items-center gap-2 px-3 py-2 rounded-[10px] bg-secondary border border-destructive">
          <Icon name="alert" size={14} tone="destructive" />
          <Text class="flex-1 text-[12px] text-destructive">File moved, deleted or unavailable</Text>
          <Control id="history-missing-actions" label="Actions" press={p.onActions} />
        </View>
      </If>

      <View class={`flex-1 ${cardSurface} p-3.5 overflow-hidden`}>
        <If
          when={p.entry.kind === "image"}
          else={
            <Scroll class="flex-1" testID="history-content" accessibilityLabel="Clipboard contents">
              <If when={p.entry.kind === "color" ? hexColor(p.entry.preview) : null}>
                {color => (
                  <View
                    testID="history-color-swatch"
                    accessibilityLabel={`Color swatch ${color()}`}
                    class="h-36 mb-3 rounded-[9px] border border-border"
                    style={{ backgroundColor: color() }}
                  />
                )}
              </If>
              <If when={excerpt() || (p.entry.kind === "text" && p.entry.preview.trim())}
                else={<Text class="text-[13px] text-foreground">{contents()}</Text>}>
                <TextPreview text={excerpt()?.text ?? p.entry.preview} path={p.entry.files[0]} truncated={excerpt()?.truncated} />
              </If>
            </Scroll>
          }
        >
          <If
            when={!p.entry.missing && failed() !== p.entry.id ? p.entry.image : null}
            else={
              <View testID="history-image-fallback" class="flex-1 items-center justify-center">
                <Text class="text-[12px] text-muted-foreground">Preview unavailable</Text>
              </View>
            }
          >
            {path => (
              <Image
                src={path()}
                accessibilityLabel="Copied image"
                class="flex-1"
                style={{ objectFit: "contain" }}
                onError={() => failed.set(p.entry.id)}
              />
            )}
          </If>
        </If>
      </View>

      <View testID="history-meta" role="region" accessibilityLabel="Clipboard metadata" class="gap-0">
        <View class="flex-row items-center justify-between py-1.5 border-b border-divider">
          <Text class="text-[12px] text-muted-foreground">Source</Text>
          <Text testID="history-meta-source" class="max-w-[78%] text-[12px] text-foreground line-clamp-1">{sourceMeta(p.entry)}</Text>
        </View>
        <View class="flex-row items-center justify-between py-1.5 border-b border-divider">
          <Text class="text-[12px] text-muted-foreground">Format</Text>
          <Text testID="history-meta-format" class="max-w-[78%] text-[12px] text-foreground line-clamp-1">{formatMeta(p.entry)}</Text>
        </View>
        <View class="flex-row items-center justify-between py-1.5">
          <Text class="text-[12px] text-muted-foreground">Copied</Text>
          <Text testID="history-meta-copied" class="text-[12px] text-foreground tabular-nums">{formatCopied(p.entry.copied_at)}</Text>
        </View>
      </View>

      <View class="flex-row items-center justify-end gap-2">
        <If when={!p.entry.missing && p.entry.kind === "image" && p.entry.image}>
          <Control id="history-ocr" label="Copy Text" press={() => p.onRun("copy-image-text", p.entry.id)} />
        </If>
        <HelpButton id="history-help" shortcuts={CLIPBOARD_SHORTCUTS} />
      </View>
    </View>
  );
}
