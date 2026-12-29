import DOMPurify from "dompurify";
import { marked } from "marked";
import { createSignal } from "solid-js";

export function MarkdownView(props: { source: string }) {
  const html = () => DOMPurify.sanitize(marked.parse(props.source, { async: false }), { FORBID_TAGS: ["style", "form", "input"], FORBID_ATTR: ["style"] });
  return <article class="markdown" aria-label="Preview" onClick={(event) => event.preventDefault()} innerHTML={html()} />;
}

export function MarkdownPreview() {
  const [source, setSource] = createSignal("# Hello\n\nThis is **Markdown** with a [link](https://example.com).\n\n- one\n- two");
  return (
    <div class="tool">
      <p>Links and web images are not opened in the preview.</p>
      <label class="field">
        Markdown
        <textarea value={source()} onInput={(event) => setSource(event.target.value)} />
      </label>
      <MarkdownView source={source()} />
    </div>
  );
}
