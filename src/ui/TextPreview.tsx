import { Text, computed } from "nsh";
import { TextView } from "nsh/base";

export type FileExcerpt = { text: string; truncated: boolean };

const options = { html: false, images: false };

export function TextPreview(p: { text: string; path?: string; truncated?: boolean }) {
  // Preserve literal line breaks in plain clips. Let NSH recognize formatted snippets.
  const snippet = computed(() => {
    if (p.path) return null;
    const doc = TextView.parse(p.text, options);
    return doc.blocks.some(block => block.type !== "paragraph" ||
      block.content.some(span => span.type !== "text" && span.type !== "break")) ? doc : null;
  });
  return (
    <>
      <If when={p.text.length} else={<Text class="text-xs text-muted-foreground">Empty file</Text>}>
        <If when={snippet() || /\.(md|markdown|mdown|mkd)$/i.test(p.path ?? "")} else={
          <Text style={{ userSelect: "text" }} class={p.path ? "font-mono text-xs text-foreground" : "text-[13px] text-foreground"}>{p.text}</Text>
        }>
          <TextView
            markdown={p.path ? p.text : null}
            document={snippet()}
            options={options}
            contextMenu={[]}
            selectable
            class="text-[13px] leading-5 text-foreground"
            classes={{ heading1: "text-lg", heading2: "text-base", heading3: "text-sm" }}
          />
        </If>
      </If>
      <If when={p.truncated}>
        <Text class="mt-3 text-xs text-muted-foreground">Preview truncated</Text>
      </If>
    </>
  );
}
