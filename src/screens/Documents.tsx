import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { createEffect, createResource, createSignal, For, Match, on, onCleanup, Show, Switch, type JSX } from "solid-js";
import { createStore } from "solid-js/store";
import { docxToHtml, epubToHtml, htmlToMarkdown } from "../documents/convert";
import { processPdf } from "../tools/documents";
import { decodeText } from "../tools/textFiles";
import { MarkdownView } from "./Markdown";

type Question = { name: string; label: string; kind: "text" | "lines" | "check" | "choice" | "other"; value: string; options: string[]; locked: boolean };
type Details = { pages: number; width: number; height: number; questions: Question[] };
type Area = { page: number; x: number; y: number; width: number; height: number };

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

async function readPlain(path: string) {
  const bytes = new Uint8Array(await invoke<ArrayBuffer>("read_document", { path }));
  if (/\.docx$/i.test(path)) return { rich: htmlToMarkdown(docxToHtml(bytes)) };
  if (/\.epub$/i.test(path)) return { rich: htmlToMarkdown(epubToHtml(bytes)) };
  const text = decodeText(bytes);
  if (/\.html?$/i.test(path)) return { rich: htmlToMarkdown(text) };
  return /\.txt$/i.test(path) ? { plain: text } : { rich: text };
}

function createDocument(extensions: string[]) {
  const [path, setPath] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [page, setPage] = createSignal(0);
  const isPdf = () => /\.pdf$/i.test(path());
  const [details] = createResource(
    () => isPdf() && { path: path(), password: password() },
    (request) => invoke<Details>("pdf_details", request),
  );
  const pages = () => (details.error ? 0 : (details.latest?.pages ?? 0));

  async function choose() {
    const picked = await open({ filters: [{ name: "Documents", extensions }] });
    if (typeof picked !== "string") return;
    setPassword("");
    setPage(0);
    setPath(picked);
  }

  const bar = () => (
    <>
      <div class="row">
        <span class="path">{path() || "No document chosen"}</span>
        <button type="button" class="primary" onClick={choose}>
          Choose document
        </button>
      </div>
      <Show when={isPdf() && details.error}>
        <p role="alert">{message(details.error)}</p>
        <label class="field">
          Password
          <input type="password" autocomplete="off" onChange={(event) => setPassword(event.target.value)} />
        </label>
      </Show>
    </>
  );
  return { path, password, page, setPage, pages, isPdf, details, bar };
}

type Opened = ReturnType<typeof createDocument>;

function PageView(props: { document: Opened; children?: JSX.Element }) {
  const [zoom, setZoom] = createSignal(1);
  const [shown, setShown] = createSignal("");
  const [failure, setFailure] = createSignal("");
  let latest = 0;
  const replace = (url: string) => {
    URL.revokeObjectURL(shown());
    setShown(url);
  };
  onCleanup(() => URL.revokeObjectURL(shown()));
  createEffect(() => {
    if (!props.document.pages()) return replace("");
    const request = { path: props.document.path(), password: props.document.password(), page: props.document.page(), scale: zoom() * 1.5 };
    const own = ++latest;
    invoke<ArrayBuffer>("pdf_page", request)
      .then((bytes) => {
        if (own !== latest) return;
        setFailure("");
        replace(URL.createObjectURL(new Blob([bytes], { type: "image/png" })));
      })
      .catch((error) => own === latest && setFailure(message(error)));
  });
  const move = (to: number) => props.document.setPage(Math.min(props.document.pages() - 1, Math.max(0, to)));
  return (
    <Show when={props.document.pages()}>
      <div class="row">
        <button type="button" disabled={props.document.page() === 0} onClick={() => move(props.document.page() - 1)}>
          Previous page
        </button>
        <label>
          Page{" "}
          <input type="number" class="short" min={1} max={props.document.pages()} value={props.document.page() + 1} onChange={(event) => move(Math.trunc(Number(event.target.value) || 1) - 1)} />
          {" of "}
          {props.document.pages()}
        </label>
        <button type="button" disabled={props.document.page() + 1 >= props.document.pages()} onClick={() => move(props.document.page() + 1)}>
          Next page
        </button>
        <button type="button" disabled={zoom() <= 0.5} onClick={() => setZoom(zoom() / 1.25)}>
          Smaller
        </button>
        <button type="button" disabled={zoom() >= 4} onClick={() => setZoom(zoom() * 1.25)}>
          Larger
        </button>
      </div>
      <Show when={failure()}>
        <p role="alert">{failure()}</p>
      </Show>
      <Show when={shown()}>
        <div class="sheet-scroll">
          <div class="sheet" style={{ width: `${zoom() * 100}%` }}>
            <img src={shown()} alt={`Page ${props.document.page() + 1}`} draggable={false} />
            {props.children}
          </div>
        </div>
      </Show>
    </Show>
  );
}

export function DocumentPreview() {
  const document = createDocument(["pdf", "docx", "epub", "md", "markdown", "html", "htm", "txt"]);
  const [plain] = createResource(() => (!document.isPdf() && document.path()) || false, readPlain);
  return (
    <div class="tool">
      <p>Shows PDF, Word, EPUB, Markdown, HTML and text files. Page design is only kept for PDF, and scripts never run.</p>
      {document.bar()}
      <PageView document={document} />
      <Show when={!document.isPdf()}>
        <Show when={!plain.error} fallback={<p role="alert">{message(plain.error)}</p>}>
          <Show when={plain()?.rich}>{(text) => <MarkdownView source={text()} />}</Show>
          <Show when={plain()?.plain !== undefined}>
            <textarea class="result" aria-label="Text" readOnly value={plain()?.plain} />
          </Show>
        </Show>
      </Show>
    </div>
  );
}

export function PdfRedaction() {
  const document = createDocument(["pdf"]);
  const [areas, setAreas] = createSignal<Area[]>([]);
  const [drawing, setDrawing] = createSignal<Area>();
  const [words, setWords] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [result, setResult] = createSignal("");
  const [failure, setFailure] = createSignal("");
  let start = { x: 0, y: 0 };
  createEffect(on(document.path, () => (setAreas([]), setResult(""), setFailure("")), { defer: true }));
  const wanted = () => words().split(/\r?\n/).filter((word) => word.trim());

  const place = (event: PointerEvent & { currentTarget: HTMLElement }) => {
    const box = event.currentTarget.getBoundingClientRect();
    const part = (value: number) => Math.min(1, Math.max(0, value));
    return { x: part((event.clientX - box.left) / box.width), y: part((event.clientY - box.top) / box.height) };
  };
  const between = (end: { x: number; y: number }): Area => ({
    page: document.page() + 1,
    x: Math.min(start.x, end.x),
    y: Math.min(start.y, end.y),
    width: Math.abs(start.x - end.x),
    height: Math.abs(start.y - end.y),
  });
  const finish = (event: PointerEvent & { currentTarget: HTMLElement }) => {
    if (!drawing()) return;
    const area = between(place(event));
    setDrawing(undefined);
    if (area.width > 0.004 && area.height > 0.004) setAreas([...areas(), area]);
  };

  async function redact() {
    setBusy(true);
    setFailure("");
    setResult("");
    try {
      const [saved, pages] = await invoke<[string, number]>("redact_pdf", { path: document.path(), password: document.password(), areas: areas(), words: wanted() });
      setResult(`${saved}\n${pages} pages were changed.`);
    } catch (error) {
      setFailure(message(error));
    } finally {
      setBusy(false);
    }
  }

  const box = (area: Area) => ({ left: `${area.x * 100}%`, top: `${area.y * 100}%`, width: `${area.width * 100}%`, height: `${area.height * 100}%` });
  return (
    <div class="tool">
      <p>
        Hidden content is deleted for good, not just covered. Pages with hidden parts become pictures, so their text can no longer be selected. Details, bookmarks, attachments and scripts of the whole file are removed. Words inside scanned pictures
        cannot be found, so mark those by hand and check the result.
      </p>
      {document.bar()}
      <Show when={document.pages()}>
        <label class="field">
          Words to remove everywhere, one per line
          <textarea value={words()} spellcheck={false} onInput={(event) => setWords(event.target.value)} />
        </label>
        <p>Drag over the page to mark an area.</p>
      </Show>
      <PageView document={document}>
        <div
          class="marks"
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
            start = place(event);
            setDrawing(between(start));
          }}
          onPointerMove={(event) => drawing() && setDrawing(between(place(event)))}
          onPointerUp={finish}
          onPointerCancel={() => setDrawing(undefined)}
        >
          <For each={[...areas(), ...(drawing() ? [drawing()!] : [])].filter((area) => area.page === document.page() + 1)}>{(area) => <div style={box(area)} />}</For>
        </div>
      </PageView>
      <Show when={document.pages()}>
        <ul class="plain">
          <For each={areas()}>
            {(area) => (
              <li class="row">
                <span>Area on page {area.page}</span>
                <button type="button" onClick={() => setAreas(areas().filter((other) => other !== area))}>
                  Remove mark
                </button>
              </li>
            )}
          </For>
        </ul>
        <div class="row">
          <button type="button" class="primary" disabled={busy() || !(areas().length || wanted().length)} onClick={redact}>
            Save redacted copy
          </button>
          <Show when={busy()}>
            <span>Working</span>
          </Show>
        </div>
      </Show>
      <Show when={failure()}>
        <p role="alert">{failure()}</p>
      </Show>
      <Show when={result()}>
        <textarea class="result" aria-label="Result" readOnly value={result()} />
      </Show>
    </div>
  );
}

export function PdfForm() {
  const document = createDocument(["pdf"]);
  const [values, setValues] = createStore<Record<string, string>>({});
  const [result, setResult] = createSignal("");
  const [failure, setFailure] = createSignal("");
  const questions = () => (document.details.error ? [] : (document.details.latest?.questions ?? []));
  createEffect(() => {
    setValues(Object.fromEntries(questions().map((question) => [question.name, question.value])));
    setResult("");
    setFailure("");
  });

  async function save() {
    setFailure("");
    setResult("");
    try {
      const changed = Object.fromEntries(questions().filter((question) => values[question.name] !== question.value).map((question) => [question.name, values[question.name]]));
      if (!Object.keys(changed).length) throw new Error("Nothing was changed.");
      setResult((await processPdf([document.path()], document.password(), { kind: "edit", edits: [{ kind: "fill", values: changed }], suffix: "-filled" })).text);
    } catch (error) {
      setFailure(message(error));
    }
  }

  return (
    <div class="tool">
      <p>Fills in the fields of a PDF form. A new file is saved beside the original. Buttons, signatures and forms made only for Adobe LiveCycle cannot be filled in here.</p>
      {document.bar()}
      <Show when={document.pages() && !questions().length}>
        <p>This PDF has no form fields.</p>
      </Show>
      <For each={questions().filter((question) => question.kind !== "other")}>
        {(question) => (
          <Switch
            fallback={
              <label class="field">
                {question.label}
                <input type="text" autocomplete="off" disabled={question.locked} value={values[question.name] ?? ""} onInput={(event) => setValues(question.name, event.target.value)} />
              </label>
            }
          >
            <Match when={question.kind === "lines"}>
              <label class="field">
                {question.label}
                <textarea disabled={question.locked} value={values[question.name] ?? ""} onInput={(event) => setValues(question.name, event.target.value)} />
              </label>
            </Match>
            <Match when={question.kind === "check"}>
              <label>
                <input type="checkbox" disabled={question.locked} checked={values[question.name] === "yes"} onChange={(event) => setValues(question.name, event.target.checked ? "yes" : "")} />
                {question.label}
              </label>
            </Match>
            <Match when={question.kind === "choice"}>
              <label class="field">
                {question.label}
                <select disabled={question.locked} onChange={(event) => setValues(question.name, event.target.value)}>
                  <For each={["", ...question.options]}>{(option) => <option selected={option === values[question.name]}>{option}</option>}</For>
                </select>
              </label>
            </Match>
          </Switch>
        )}
      </For>
      <Show when={questions().length}>
        <button type="button" class="primary" onClick={save}>
          Save filled copy
        </button>
      </Show>
      <Show when={failure()}>
        <p role="alert">{failure()}</p>
      </Show>
      <Show when={result()}>
        <textarea class="result" aria-label="Result" readOnly value={result()} />
      </Show>
      <PageView document={document} />
    </div>
  );
}
