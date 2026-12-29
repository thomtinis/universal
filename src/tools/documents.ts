import { invoke } from "@tauri-apps/api/core";
import { createTwoFilesPatch } from "diff";
import DOMPurify from "dompurify";
import { marked } from "marked";
import { docxToHtml, epubToHtml, htmlToMarkdown, htmlToText } from "../documents/convert.ts";
import { markdownBlocks, textBlocks, type Block } from "../documents/layout.ts";
import { parseSubtitles, shiftSubtitles, writeSubtitles, type SubtitleKind } from "../documents/subtitles.ts";
import { dataUrl } from "../images/load.ts";
import { report, type FileReply } from "./audio.ts";
import { decodeText, pickedFile, readBytes, textInput } from "./textFiles.ts";
import { check, choice, color, file, lines, number, password, path, paths, readNumber, readWhole, splitLines, text, type Field, type Files, type FormTool, type Output, type Values } from "./tool.ts";

const page = { category: "Documents", needsPage: true } as const;
const batch = { ...page, cancels: true } as const;
const filesField = paths("files", "PDF files");
const fileField = path("file", "PDF file");
const passwordField = password("password", "Password, only if the PDF needs one");
const pagesField = text("pages", "Pages, such as 1-3, 5. Empty for all");
const savedNote = "New files are saved beside the originals, which stay unchanged.";
const signedNote = "Digital signatures become invalid when a file changes.";
const papers: Record<string, string> = { A4: "a4", A5: "a5", A3: "a3", "US Letter": "letter", "US Legal": "legal" };
const list = (values: Values) => (values.files ?? values.file).split("\n").filter(Boolean);
const bytesImage = (bytes: ArrayBuffer) => dataUrl(new Blob([bytes], { type: "image/png" }));

export async function processPdf(files: readonly string[], secret: string, job: { kind: string } & Record<string, unknown>) {
  if (!files.length) throw new Error("Choose a file first.");
  return report(await invoke<FileReply[]>("process_pdf", { paths: files, password: secret, job }));
}

type Recipe = Pick<FormTool, "id" | "name" | "description" | "keywords" | "note"> & {
  action: string;
  fields: readonly Field[];
  suffix: string;
  edit: (values: Values) => { kind: string } & Record<string, unknown>;
};

const recipe = ({ fields, suffix, edit, note, ...tool }: Recipe): FormTool => ({
  ...tool,
  ...batch,
  note: [note, savedNote, signedNote].filter(Boolean).join(" "),
  fields: [filesField, ...fields, passwordField],
  run: (values) => processPdf(list(values), values.password, { kind: "edit", edits: [edit(values)], suffix }),
});

const millimetres = (value: string, label: string) => readNumber(value, label, 0, 5000);

function layoutOf(values: Values, title = "") {
  return { paper: papers[values.paper], landscape: values.landscape === "yes", margin: millimetres(values.margin, "The margin"), size: readNumber(values.size, "Text size", 4, 72), title };
}

const layoutFields = [choice("paper", "Paper", Object.keys(papers)), check("landscape", "Landscape"), number("margin", "Margin in mm", "20"), number("size", "Text size", "11")];

async function writePdf(blocks: readonly Block[], values: Values, name: string): Promise<Output> {
  const made = await invoke<{ bytes: number[]; pages: number; missing: number }>("write_pdf", { blocks, layout: layoutOf(values, name) });
  return {
    text: `${made.pages} pages, ${(made.bytes.length / 1000).toFixed(1)} KB. Choose where to save the file.`,
    notice: made.missing ? `${made.missing} different characters are not in any installed font and show as empty boxes.` : undefined,
    file: { name: `${name}.pdf`, bytes: Uint8Array.from(made.bytes) },
  };
}

const baseName = (files: Files, fallback: string) => files.file?.[0]?.name.replace(/\.[^.]*$/, "") ?? fallback;
const textFile = (content: string, name: string, notice?: string): Output => ({ text: content, notice, file: { name, bytes: new TextEncoder().encode(content) } });

const strengths: Record<string, string> = { Medium: "medium", "Light, best pictures": "light", "Strong, smallest file": "strong", "Without any loss": "lossless" };
const subtitleKinds: Record<string, SubtitleKind> = { SRT: "srt", VTT: "vtt", ASS: "ass" };
const targets = ["Markdown", "Plain text"];

export const documentTools: FormTool[] = [
  {
    ...batch,
    id: "pdf-compress",
    name: "PDF compressor",
    description: "Make PDF files smaller by shrinking their pictures.",
    keywords: "reduce size optimize",
    action: "Compress",
    note: `Text and drawings stay sharp. Pictures lose some quality unless you choose no loss. ${savedNote} ${signedNote}`,
    fields: [filesField, choice("strength", "Strength", Object.keys(strengths)), passwordField],
    run: (values) => processPdf(list(values), values.password, { kind: "compress", strength: strengths[values.strength] }),
  },
  {
    ...batch,
    id: "pdf-merge",
    name: "PDF merger",
    description: "Join several PDF files into one, in the order you choose.",
    keywords: "combine",
    action: "Merge",
    note: `Bookmarks come from the first file only, and links by name can stop working. Remove passwords first. ${savedNote} ${signedNote}`,
    fields: [filesField],
    run: (values) => processPdf(list(values), "", { kind: "merge" }),
  },
  {
    ...batch,
    id: "pdf-split",
    name: "PDF splitter",
    description: "Cut a PDF into parts of equal length or at pages you choose.",
    action: "Split",
    note: `Bookmarks are left out of the parts. ${savedNote} ${signedNote}`,
    fields: [filesField, number("every", "Pages per part", "1"), lines("groups", "Or your own parts, one per line, such as 1-3"), passwordField],
    run: (values) => {
      const groups = splitLines(values.groups).filter((line) => line.trim());
      const every = groups.length ? null : readWhole(values.every, "Pages per part", 1, 100_000);
      return processPdf(list(values), values.password, { kind: "split", every, groups });
    },
  },
  recipe({
    id: "pdf-extract",
    name: "PDF page extractor",
    description: "Copy chosen pages into a new PDF.",
    keywords: "pages save",
    action: "Extract",
    suffix: "-pages",
    note: "Bookmarks are left out.",
    fields: [text("pages", "Pages to keep, such as 1-3, 5", "1")],
    edit: ({ pages }) => ({ kind: "keep", pages }),
  }),
  recipe({
    id: "pdf-rotate",
    name: "PDF page rotation",
    description: "Turn all pages or only some of them.",
    keywords: "rotate",
    action: "Rotate",
    suffix: "-rotated",
    fields: [pagesField, choice("degrees", "Turn clockwise by", ["90", "180", "270"])],
    edit: ({ pages, degrees }) => ({ kind: "rotate", pages, degrees: Number(degrees) }),
  }),
  recipe({
    id: "pdf-reorder",
    name: "PDF page order",
    description: "Reorder, repeat or remove pages.",
    keywords: "reorder reverse delete sort",
    action: "Save new order",
    suffix: "-reordered",
    note: "Write 9-1 to reverse nine pages. Pages you leave out are removed, and bookmarks with them.",
    fields: [text("pages", "New order, such as 3, 1, 2, 4-9", "2, 1"), check("remove", "Remove these pages instead and keep the rest")],
    edit: ({ pages, remove }) => {
      if (!pages.trim()) throw new Error("Enter the pages.");
      return { kind: remove ? "remove" : "keep", pages };
    },
  }),
  recipe({
    id: "pdf-crop",
    name: "PDF cropper",
    description: "Cut the edges off PDF pages.",
    keywords: "margins trim",
    action: "Crop",
    suffix: "-cropped",
    note: "The cut edges are hidden, not deleted. Use PDF redaction to remove private content for good.",
    fields: [pagesField, number("left", "Left in mm", "10"), number("top", "Top in mm", "10"), number("right", "Right in mm", "10"), number("bottom", "Bottom in mm", "10")],
    edit: ({ pages, left, top, right, bottom }) => ({
      kind: "crop",
      pages,
      left: millimetres(left, "Left"),
      top: millimetres(top, "Top"),
      right: millimetres(right, "Right"),
      bottom: millimetres(bottom, "Bottom"),
    }),
  }),
  recipe({
    id: "pdf-numbers",
    name: "PDF page numbers",
    description: "Write page numbers onto PDF pages.",
    keywords: "numbering footer header",
    action: "Add numbers",
    suffix: "-numbered",
    fields: [
      pagesField,
      text("text", "Text, with {page} and {pages}", "{page} / {pages}"),
      number("first", "First number", "1"),
      choice("edge", "Edge", ["Bottom", "Top"]),
      choice("side", "Side", ["Middle", "Left", "Right"]),
      number("size", "Text size", "10"),
    ],
    edit: ({ pages, text, first, edge, side, size }) => ({
      kind: "number",
      pages,
      text,
      first: readWhole(first, "First number", -1_000_000, 1_000_000),
      top: edge === "Top",
      side: side.toLowerCase(),
      size: readNumber(size, "Text size", 4, 72),
    }),
  }),
  recipe({
    id: "pdf-watermark",
    name: "PDF watermark",
    description: "Put a text or a picture across PDF pages.",
    keywords: "stamp draft confidential logo",
    action: "Add watermark",
    suffix: "-watermarked",
    note: "A watermark can be removed by someone with the right software.",
    fields: [
      pagesField,
      text("text", "Text", "DRAFT"),
      path("picture", "Picture instead of the text"),
      number("angle", "Angle in degrees", "45"),
      number("opacity", "Strength in percent", "25"),
      number("width", "Width in percent of the page", "70"),
      color("color", "Text color", "#c0392b"),
      check("behind", "Behind the content"),
    ],
    edit: ({ pages, text, picture, angle, opacity, width, color, behind }) => ({
      kind: "watermark",
      pages,
      text,
      picture: picture || null,
      angle: readNumber(angle, "Angle", -360, 360),
      opacity: readNumber(opacity, "Strength", 1, 100) / 100,
      width: readNumber(width, "Width", 5, 100) / 100,
      color: [1, 3, 5].map((start) => parseInt(color.slice(start, start + 2), 16)),
      behind: behind === "yes",
    }),
  }),
  {
    ...batch,
    id: "pdf-images",
    name: "PDF to images",
    description: "Save PDF pages as PNG, JPG or WEBP pictures.",
    keywords: "render export jpg png",
    action: "Convert",
    note: savedNote,
    fields: [filesField, pagesField, choice("format", "Format", ["PNG", "JPG", "WEBP", "TIFF"]), number("dpi", "Resolution in DPI", "150"), passwordField],
    run: (values) => {
      const format = { JPG: "jpeg" }[values.format] ?? values.format.toLowerCase();
      return processPdf(list(values), values.password, { kind: "images", pages: values.pages, dpi: readNumber(values.dpi, "Resolution", 18, 1200), format });
    },
  },
  {
    ...batch,
    id: "images-pdf",
    name: "Images to PDF",
    description: "Turn pictures into one PDF, one picture per page.",
    keywords: "jpg png scan photo",
    action: "Create PDF",
    note: `JPG pictures are stored unchanged. The PDF is saved beside the first picture.`,
    fields: [paths("files", "Pictures"), choice("paper", "Paper", ["Fit to the picture", ...Object.keys(papers)]), number("margin", "Margin in mm", "0")],
    run: (values) => processPdf(list(values), "", { kind: "fromImages", layout: { paper: papers[values.paper] ?? "fit", margin: millimetres(values.margin, "The margin") } }),
  },
  {
    ...page,
    id: "pdf-details",
    name: "PDF details",
    description: "Show what a PDF says about its title, author and software.",
    keywords: "metadata properties info",
    action: "Show",
    fields: [fileField, passwordField],
    run: async (values) => {
      if (!values.file) throw new Error("Choose a file first.");
      const found = await invoke<{ pages: number; width: number; height: number; version: string; protected: boolean; values: Record<string, string>; questions: unknown[] }>("pdf_details", { path: values.file, password: values.password });
      const size = [found.width, found.height].map((side) => Math.round((side / 72) * 25.4)).join(" x ");
      const rows = [`Pages: ${found.pages}`, `First page: ${size} mm`, `PDF version: ${found.version}`, `Protected: ${found.protected ? "yes" : "no"}`, `Form fields: ${found.questions.length}`];
      return [...rows, ...Object.entries(found.values).map(([key, value]) => `${key}: ${value}`)].join("\n");
    },
  },
  recipe({
    id: "pdf-metadata",
    name: "PDF details editor",
    description: "Change or remove the title, author, subject and keywords.",
    keywords: "metadata properties privacy",
    action: "Save details",
    suffix: "-details",
    note: "Empty fields are removed from the file.",
    fields: [text("Title", "Title"), text("Author", "Author"), text("Subject", "Subject"), text("Keywords", "Keywords"), check("clear", "Also remove software names and dates", true)],
    edit: ({ Title, Author, Subject, Keywords, clear }) => ({ kind: "describe", values: { Title, Author, Subject, Keywords }, clear: clear === "yes" }),
  }),
  {
    ...batch,
    id: "pdf-text",
    name: "PDF text extractor",
    description: "Copy the text out of a PDF.",
    keywords: "extract read words",
    action: "Read text",
    note: "Columns and tables become plain lines. Scanned pages have no text to copy.",
    fields: [fileField, pagesField, passwordField],
    fileName: "text.txt",
    run: async (values) => {
      if (!values.file) throw new Error("Choose a file first.");
      const found = await invoke<string>("pdf_text", { path: values.file, password: values.password, pages: values.pages });
      if (!found) throw new Error("No text was found. This may be a scan.");
      return found;
    },
  },
  {
    ...batch,
    id: "pdf-protect",
    name: "PDF password protection",
    description: "Encrypt a PDF so that it only opens with a password.",
    keywords: "encrypt lock aes security",
    action: "Protect",
    note: `Uses AES-256. A lost password cannot be recovered, so keep it safe. Limits on printing, copying and changing only work in programs that respect them. ${savedNote}`,
    fields: [
      filesField,
      { ...password("user", "Password for opening"), once: true },
      { ...password("repeat", "Repeat the password for opening"), once: true },
      { ...password("owner", "Owner password, needed for limits"), once: true },
      check("print", "Allow printing", true),
      check("copy", "Allow copying", true),
      check("change", "Allow changes", true),
      { ...password("password", "Current password, only if the PDF has one"), once: true },
    ],
    run: ({ user, repeat, owner, print, copy, change, ...values }) => {
      if (user !== repeat) throw new Error("The two passwords for opening differ.");
      return processPdf(list(values), values.password, { kind: "protect", user, owner, rights: { print: print === "yes", copy: copy === "yes", change: change === "yes" } });
    },
  },
  {
    ...batch,
    id: "pdf-unlock",
    name: "PDF password removal",
    description: "Save a copy without a password when you know it and are allowed to.",
    keywords: "decrypt unlock",
    action: "Remove password",
    note: `You need the right password. If the owner has set limits, you need the owner password. Passwords are never guessed. ${savedNote}`,
    fields: [filesField, { ...password("password", "Password"), once: true }],
    run: (values) => processPdf(list(values), values.password, { kind: "unlock" }),
  },
  {
    ...page,
    id: "pdf-repair",
    name: "PDF repair",
    description: "Rebuild damaged PDF files as far as possible.",
    keywords: "broken corrupt recover",
    action: "Repair",
    note: `Content that is missing from the file cannot be brought back. ${savedNote}`,
    fields: [fileField],
    run: async (values) => {
      if (!values.file) throw new Error("Choose a file first.");
      const [saved, pages, empty] = await invoke<[string, number, number]>("repair_pdf", { path: values.file });
      return { text: saved, notice: `${pages} pages were found.${empty ? ` ${empty} of them are blank, so check the result.` : ""}` };
    },
  },
  {
    ...batch,
    id: "pdf-compare",
    name: "PDF comparison",
    description: "Find changed words and changed looks between two PDF files.",
    keywords: "difference diff versions",
    action: "Compare",
    fields: [path("before", "Older PDF"), path("after", "Newer PDF"), passwordField],
    note: "Changes are marked red in the picture of the first page that differs.",
    run: async ({ before, after, password }) => {
      if (!before || !after) throw new Error("Choose both files.");
      const found = await invoke<{ page: number; before: string; after: string; changed: number }[]>("compare_pdfs", { before, after, password });
      const different = found.filter((entry) => entry.changed > 0 || entry.before !== entry.after);
      if (!different.length) return `All ${found.length} pages look the same and have the same text.`;
      const image = await bytesImage(await invoke<ArrayBuffer>("compare_pdf_page", { before, after, password, page: different[0].page - 1 }));
      const summary = different.map((entry) => `Page ${entry.page}: ${entry.before === entry.after ? "same text" : "text differs"}, ${entry.changed.toFixed(2)}% of the picture differs`);
      const joined = (side: "before" | "after") => found.map((entry) => entry[side]).join("\n\n");
      const patch = createTwoFilesPatch("Older", "Newer", joined("before"), joined("after"), "", "", { context: 1, timeout: 5000 });
      return { text: `${different.length} of ${found.length} pages differ\n${summary.join("\n")}\n\n${patch ?? "The texts are too different to compare line by line."}`, image };
    },
  },
  {
    ...page,
    id: "text-pdf",
    name: "Text to PDF",
    description: "Turn plain text or a text file into a PDF.",
    keywords: "txt create write",
    action: "Create PDF",
    fields: [lines("input", "Text"), file("file", "Or a text file"), ...layoutFields],
    run: async (values, files) => {
      const source = await textInput(values, files);
      if (!source.trim()) throw new Error("Enter a text or choose a file.");
      return writePdf(textBlocks(source), values, baseName(files, "text"));
    },
  },
  {
    ...page,
    id: "markdown-pdf",
    name: "Markdown to PDF",
    description: "Turn Markdown into a PDF with headings, lists, code and tables.",
    keywords: "md convert print",
    action: "Create PDF",
    note: "Pictures are replaced by their description, and links are written out.",
    fields: [lines("input", "Markdown"), file("file", "Or a Markdown file"), ...layoutFields],
    run: async (values, files) => {
      const blocks = markdownBlocks(await textInput(values, files));
      if (!blocks.length) throw new Error("Enter some Markdown or choose a file.");
      return writePdf(blocks, values, baseName(files, "document"));
    },
  },
  {
    ...page,
    id: "markdown-html",
    name: "Markdown to HTML",
    description: "Turn Markdown into clean HTML or a whole web page.",
    keywords: "md convert website",
    action: "Convert",
    note: "Scripts inside the Markdown are removed.",
    fields: [lines("input", "Markdown", "# Title\n\nSome **bold** text."), file("file", "Or a Markdown file"), check("whole", "Whole page with a simple design", true)],
    run: async (values, files) => {
      const name = baseName(files, "document");
      const body = DOMPurify.sanitize(marked.parse(await textInput(values, files), { async: false }));
      if (!values.whole) return textFile(body, `${name}.html`);
      const title = name.replace(/&/g, "&amp;").replace(/</g, "&lt;");
      const style = "body{max-width:46rem;margin:2rem auto;padding:0 1rem;font:1rem/1.6 system-ui,sans-serif}pre{overflow:auto;padding:1rem;background:#f3f3f3}table{border-collapse:collapse}td,th{border:1px solid #ccc;padding:.3rem .6rem}img{max-width:100%}blockquote{margin-left:0;padding-left:1rem;border-left:3px solid #ccc}";
      return textFile(`<!doctype html>\n<html>\n<head>\n<meta charset="utf-8">\n<meta name="viewport" content="width=device-width">\n<title>${title}</title>\n<style>${style}</style>\n</head>\n<body>\n${body}</body>\n</html>\n`, `${name}.html`);
    },
  },
  {
    ...page,
    id: "html-markdown",
    name: "HTML to Markdown",
    description: "Turn HTML code or a saved web page into Markdown.",
    keywords: "convert md website",
    action: "Convert",
    note: "Designs, scripts and forms are left out.",
    fields: [lines("input", "HTML", "<h1>Title</h1><p>Some <b>bold</b> text.</p>"), file("file", "Or an HTML file"), choice("target", "Convert to", targets)],
    run: async (values, files) => {
      const source = await textInput(values, files);
      const plain = values.target === "Plain text";
      return textFile(plain ? htmlToText(source) : htmlToMarkdown(source), `${baseName(files, "document")}.${plain ? "txt" : "md"}`);
    },
  },
  {
    ...page,
    id: "docx-text",
    name: "Word to text or Markdown",
    description: "Read DOCX files and keep headings, lists, tables and links.",
    keywords: "docx convert md microsoft office",
    action: "Convert",
    note: "Pictures, comments, footnotes, headers, footers and page design are left out. Tracked deletions are left out and insertions are kept.",
    fields: [file("file", "DOCX file"), choice("target", "Convert to", targets)],
    run: async (values, files) => {
      const html = docxToHtml(await readBytes(pickedFile(files)));
      const plain = values.target === "Plain text";
      return textFile(plain ? htmlToText(html) : htmlToMarkdown(html), `${baseName(files, "document")}.${plain ? "txt" : "md"}`);
    },
  },
  {
    ...page,
    id: "epub-text",
    name: "E-book to text",
    description: "Read the text of an EPUB book.",
    keywords: "epub convert md",
    action: "Convert",
    note: "Pictures are left out. Copy-protected books cannot be read.",
    fields: [file("file", "EPUB file"), choice("target", "Convert to", ["Plain text", "Markdown"])],
    run: async (values, files) => {
      const html = epubToHtml(await readBytes(pickedFile(files)));
      const plain = values.target === "Plain text";
      return textFile(plain ? htmlToText(html) : htmlToMarkdown(html), `${baseName(files, "book")}.${plain ? "txt" : "md"}`);
    },
  },
  {
    ...page,
    id: "subtitle-converter",
    name: "Subtitle converter",
    description: "Convert subtitles between SRT, VTT and ASS.",
    keywords: "srt vtt ass ssa captions",
    action: "Convert",
    note: "Times, text, bold and italic are kept. Colors, fonts, positions and effects are lost.",
    fields: [file("file", "Subtitle file"), choice("target", "Convert to", Object.keys(subtitleKinds))],
    run: async ({ target }, files) => {
      const kind = subtitleKinds[target];
      const cues = parseSubtitles(decodeText(await readBytes(pickedFile(files))));
      return textFile(writeSubtitles(cues, kind), `${baseName(files, "subtitles")}.${kind}`, `${cues.length} subtitles`);
    },
  },
  {
    ...page,
    id: "subtitle-timing",
    name: "Subtitle timing",
    description: "Move subtitles earlier or later, or change their speed.",
    keywords: "srt vtt ass sync delay shift frame rate",
    action: "Change times",
    note: "To adapt subtitles from 23.976 to 25 frames per second, enter both numbers. Only times, text, bold and italic are kept.",
    fields: [file("file", "Subtitle file"), number("delay", "Seconds to add, negative for earlier", "0.5"), number("from", "Old frames per second", "25"), number("to", "New frames per second", "25")],
    run: async ({ delay, from, to }, files) => {
      const picked = pickedFile(files);
      const kind = (/\.(srt|vtt|ass|ssa)$/i.exec(picked.name)?.[1].toLowerCase() ?? "srt").replace("ssa", "ass") as SubtitleKind;
      const speed = readNumber(from, "Old frames per second", 1, 1000) / readNumber(to, "New frames per second", 1, 1000);
      const cues = parseSubtitles(decodeText(await readBytes(picked)));
      const moved = shiftSubtitles(cues, readNumber(delay, "Seconds", -86_400, 86_400), speed);
      const lost = cues.length - moved.length;
      return textFile(writeSubtitles(moved, kind), `${baseName(files, "subtitles")}-timed.${kind}`, `${moved.length} subtitles${lost ? `, ${lost} before the start were removed` : ""}`);
    },
  },
];
