import { decodeText } from "./textFiles.ts";
import { file, lines, type Files, type FormTool, type Values } from "./tool.ts";

type Finding = { line: number; problem: string; tag: string };
type Node = { nodeName: string; attrs?: { name: string; value: string }[]; childNodes?: Node[]; content?: Node; value?: string; sourceCodeLocation?: { startLine: number } | null };

const vague = /^(image|img|picture|photo|graphic|icon|logo|bild|foto|spacer|untitled)[\s\d_.-]*$/i;
const fileLike = /\.(jpe?g|png|gif|webp|svg|avif|bmp)$|^(img|dsc|image)[_-]?\d+$/i;

const attribute = (node: Node, name: string) => node.attrs?.find((entry) => entry.name === name)?.value;
const contentOf = (node: Node): Node[] => [...(node.childNodes ?? []), ...(node.content ? [node.content] : [])];
const plain = (node: Node): string => (node.nodeName === "#text" ? (node.value ?? "") : contentOf(node).map(plain).join(""));

function named(node: Node): boolean {
  if (attribute(node, "aria-label")?.trim() || attribute(node, "aria-labelledby")?.trim() || attribute(node, "title")?.trim()) return true;
  if (plain(node).trim()) return true;
  return contentOf(node).some((child) => (child.nodeName === "img" && !!attribute(child, "alt")?.trim()) || named(child));
}

function inspect(node: Node, linked: boolean, found: Finding[]) {
  const alt = attribute(node, "alt");
  const add = (problem: string) => found.push({ line: node.sourceCodeLocation?.startLine ?? 0, problem, tag: `<${node.nodeName}${attribute(node, "src") ? ` src="${attribute(node, "src")!.slice(0, 80)}"` : ""}>` });
  const hidden = attribute(node, "aria-hidden") === "true" || ["presentation", "none"].includes(attribute(node, "role") ?? "");
  const labelled = !!(attribute(node, "aria-label")?.trim() || attribute(node, "aria-labelledby")?.trim());
  const isPicture = node.nodeName === "img" || node.nodeName === "area" || (node.nodeName === "input" && attribute(node, "type")?.toLowerCase() === "image");
  if (isPicture && !hidden && !labelled) {
    if (alt === undefined) add("Alt text is missing");
    else if (!alt.trim()) {
      if (node.nodeName !== "img") add("Alt text is empty, but this can be clicked");
    } else if (fileLike.test(alt.trim())) add(`Alt text is a file name: "${alt}"`);
    else if (vague.test(alt.trim())) add(`Alt text says too little: "${alt}"`);
    else if (alt.length > 150) add(`Alt text is long, ${alt.length} characters`);
    else if (alt.trim() === attribute(node, "title")?.trim()) add("Title repeats the alt text");
  }
  if (node.nodeName === "svg" && !hidden && !linked && !labelled && !contentOf(node).some((child) => child.nodeName === "title")) add("Drawing has no title or label");
  if ((node.nodeName === "a" && attribute(node, "href") !== undefined) || node.nodeName === "button") {
    if (!named(node)) add("Link or button has no readable name");
    linked = true;
  }
  for (const child of contentOf(node)) inspect(child, linked, found);
}

export async function checkAltText(html: string) {
  if (!html.trim()) return "";
  const { parse } = await import("parse5");
  const found: Finding[] = [];
  const document = parse(html, { sourceCodeLocationInfo: true }) as unknown as Node;
  inspect(document, false, found);
  const count = (node: Node): number => Number(node.nodeName === "img") + contentOf(node).map(count).reduce((sum, value) => sum + value, 0);
  const images = count(document);
  return {
    text: found.map(({ line, problem, tag }) => `Line ${line}: ${problem}\n  ${tag}`).join("\n") || "No problems were found.",
    notice: `${images} images checked, ${found.length} problems. Only a person can tell whether a text describes its image well.`,
  };
}

export const readingTools: FormTool[] = [
  {
    id: "alt-text",
    name: "Alt text checker",
    description: "Find images, links and buttons in HTML that screen readers cannot describe.",
    category: "Everyday utilities",
    keywords: "accessibility html images wcag screen reader",
    action: "Check",
    fields: [file("file", "HTML file"), lines("html", "Or paste HTML")],
    note: "An empty alt text is fine for images that are only decoration.",
    run: async ({ html }: Values, { file: picked = [] }: Files) => checkAltText(picked[0] ? decodeText(new Uint8Array(await picked[0].arrayBuffer())) : html),
  },
];
