import { XMLParser } from "fast-xml-parser";
import { unzipSync } from "fflate";
import TurndownService from "turndown";

const MAX_UNPACKED_BYTES = 300_000_000;
const lists = /^(ul|ol)$/i;

export function unpack(bytes: Uint8Array) {
  let total = 0;
  try {
    return unzipSync(bytes, {
      filter: ({ name, originalSize }) => {
        if (!/\.(xml|rels|opf|x?html?)$/i.test(name)) return false;
        total += originalSize;
        if (total > MAX_UNPACKED_BYTES) throw new Error("The document is too large when unpacked.");
        return true;
      },
    });
  } catch (error) {
    throw new Error(error instanceof Error && error.message.startsWith("The document") ? error.message : "The document is damaged or not supported.");
  }
}

function converter(plain: boolean) {
  const service = new TurndownService({ headingStyle: "atx", bulletListMarker: "-", codeBlockStyle: "fenced", hr: "---" });
  service.remove(["script", "style", "title", "noscript", "template", "iframe", "object"] as TurndownService.Filter);
  const cells = (row: Node) =>
    Array.from(row.childNodes)
      .filter((cell) => /^t[dh]$/i.test(cell.nodeName))
      .map((cell) => (plain ? cell.textContent ?? "" : service.turndown((cell as HTMLElement).innerHTML)).replace(/\s*\n\s*/g, " ").trim());
  service.addRule("tables", {
    filter: "table",
    replacement: (_, table) => {
      const rows = Array.from((table as HTMLElement).getElementsByTagName("tr")).map(cells).filter((row) => row.length);
      const width = Math.max(0, ...rows.map((row) => row.length));
      if (!width) return "";
      if (plain) return `\n\n${rows.map((row) => row.join("\t")).join("\n")}\n\n`;
      const line = (row: string[]) => `| ${Array.from({ length: width }, (_, index) => (row[index] ?? "").replace(/\|/g, "\\|")).join(" | ")} |`;
      return `\n\n${[line(rows[0]), `|${" --- |".repeat(width)}`, ...rows.slice(1).map(line)].join("\n")}\n\n`;
    },
  });
  if (plain) {
    service.escape = (text) => text;
    service.addRule("simple", { filter: ["strong", "b", "em", "i", "code", "a"], replacement: (content) => content });
    service.addRule("titles", { filter: ["h1", "h2", "h3", "h4", "h5", "h6"], replacement: (content) => `\n\n${content}\n\n` });
    service.addRule("pictures", { filter: ["img"], replacement: () => "" });
    service.addRule("preformatted", { filter: "pre", replacement: (_, node) => `\n\n${node.textContent}\n\n` });
  } else {
    service.addRule("struck", { filter: ["del", "s"], replacement: (content) => `~~${content}~~` });
    service.addRule("items", {
      filter: "li",
      replacement: (content, node) => {
        const parent = node.parentNode as HTMLElement | null;
        const ordered = parent && lists.test(parent.nodeName) && parent.nodeName.toLowerCase() === "ol";
        const place = parent ? Array.from(parent.childNodes).filter((item) => /^li$/i.test(item.nodeName)).indexOf(node as ChildNode) : 0;
        const marker = ordered ? `${Number((parent as HTMLElement).getAttribute("start") ?? 1) + place}. ` : "- ";
        return `${marker}${content.trim().replace(/\n/g, `\n${" ".repeat(marker.length)}`)}\n`;
      },
    });
  }
  return service;
}

export const htmlToMarkdown = (html: string) => (html.trim() ? converter(false).turndown(html) : "");
export const htmlToText = (html: string) => (html.trim() ? converter(true).turndown(html) : "");

type Node_ = Record<string, unknown>;
type Element_ = { name: string; attributes: Record<string, string>; children: Element_[]; text: string };

const parser = new XMLParser({ preserveOrder: true, ignoreAttributes: false, attributeNamePrefix: "", trimValues: false, parseTagValue: false });

function element(node: Node_): Element_ {
  const name = Object.keys(node).find((key) => key !== ":@") ?? "";
  if (name === "#text") return { name, attributes: {}, children: [], text: String(node[name]) };
  return { name, attributes: (node[":@"] ?? {}) as Record<string, string>, children: ((node[name] ?? []) as Node_[]).map(element), text: "" };
}

function parseXml(files: Record<string, Uint8Array>, name: string): Element_ {
  const bytes = files[name];
  if (!bytes) throw new Error("The document is damaged or not supported.");
  return { name: "", attributes: {}, children: (parser.parse(new TextDecoder().decode(bytes)) as Node_[]).map(element), text: "" };
}

const local = (name: string) => name.replace(/^.*:/, "");
const child = (parent: Element_ | undefined, name: string) => parent?.children.find((item) => local(item.name) === name);
const attribute = (item: Element_ | undefined, name: string) => (item ? Object.entries(item.attributes).find(([key]) => local(key) === name)?.[1] : undefined);

function all(parent: Element_, name: string): Element_[] {
  return parent.children.flatMap((item) => [...(local(item.name) === name ? [item] : []), ...all(item, name)]);
}

const isOn = (item: Element_ | undefined) => item !== undefined && !["0", "false", "none", "off"].includes(attribute(item, "val") ?? "");
const escapeHtml = (text: string) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export function docxToHtml(bytes: Uint8Array) {
  const files = unpack(bytes);
  const links = new Map<string, string>();
  if (files["word/_rels/document.xml.rels"]) {
    for (const link of all(parseXml(files, "word/_rels/document.xml.rels"), "Relationship")) links.set(attribute(link, "Id") ?? "", attribute(link, "Target") ?? "");
  }
  const headings = new Map<string, number>();
  if (files["word/styles.xml"]) {
    for (const style of all(parseXml(files, "word/styles.xml"), "style")) {
      const title = attribute(child(style, "name"), "val") ?? "";
      const level = /^heading (\d)$/i.exec(title)?.[1] ?? (/^title$/i.test(title) ? "1" : undefined);
      if (level) headings.set(attribute(style, "styleId") ?? "", Math.min(6, Number(level)));
    }
  }
  const ordered = new Set<string>();
  if (files["word/numbering.xml"]) {
    const numbering = parseXml(files, "word/numbering.xml");
    const shapes = new Map<string, string[]>();
    for (const shape of all(numbering, "abstractNum")) {
      shapes.set(attribute(shape, "abstractNumId") ?? "", all(shape, "lvl").filter((level) => !["bullet", "none"].includes(attribute(child(level, "numFmt"), "val") ?? "bullet")).map((level) => attribute(level, "ilvl") ?? ""));
    }
    for (const list of all(numbering, "num")) {
      for (const level of shapes.get(attribute(child(list, "abstractNumId"), "val") ?? "") ?? []) ordered.add(`${attribute(list, "numId")}/${level}`);
    }
  }

  function inline(items: readonly Element_[]): string {
    return items
      .map((item) => {
        const name = local(item.name);
        if (["del", "moveFrom", "pPr", "rPr", "sectPr", "instrText"].includes(name)) return "";
        if (name === "hyperlink") {
          const target = links.get(attribute(item, "id") ?? "");
          return target ? `<a href="${escapeHtml(target)}">${inline(item.children)}</a>` : inline(item.children);
        }
        if (name === "r") {
          const look = child(item, "rPr");
          let html = item.children
            .map((part) => {
              const kind = local(part.name);
              if (kind === "t") return escapeHtml(part.children.map((text) => text.text).join(""));
              if (kind === "tab") return " ";
              if (kind === "br" || kind === "cr") return "<br>";
              if (kind === "noBreakHyphen") return "-";
              return kind === "AlternateContent" ? inline(all(part, "Fallback").flatMap((other) => all(other, "p"))) : "";
            })
            .join("");
          if (!html.trim()) return html;
          if (isOn(child(look, "b"))) html = `<strong>${html}</strong>`;
          if (isOn(child(look, "i"))) html = `<em>${html}</em>`;
          return isOn(child(look, "strike")) ? `<del>${html}</del>` : html;
        }
        return inline(item.children);
      })
      .join("");
  }

  function blocks(items: readonly Element_[]): string {
    let html = "";
    const open: string[] = [];
    const closeTo = (depth: number) => {
      while (open.length > depth) html += `</li></${open.pop()}>`;
    };
    for (const item of items) {
      const name = local(item.name);
      if (name === "p") {
        const look = child(item, "pPr");
        const level = headings.get(attribute(child(look, "pStyle"), "val") ?? "");
        const list = child(look, "numPr");
        const id = attribute(child(list, "numId"), "val");
        const text = inline(item.children);
        if (id && id !== "0" && !level) {
          const depth = Math.min(8, Number(attribute(child(list, "ilvl"), "val") ?? 0));
          const tag = ordered.has(`${id}/${depth}`) ? "ol" : "ul";
          closeTo(depth + 1);
          if (open.length === depth + 1) {
            if (open[depth] === tag) html += "</li>";
            else closeTo(depth);
          }
          while (open.length <= depth) {
            open.push(tag);
            html += open.length <= depth ? `<${tag}><li>` : `<${tag}>`;
          }
          html += `<li>${text}`;
          continue;
        }
        closeTo(0);
        if (text.trim()) html += level ? `<h${level}>${text}</h${level}>` : `<p>${text}</p>`;
      } else if (name === "tbl") {
        closeTo(0);
        const rows = item.children.filter((row) => local(row.name) === "tr");
        html += `<table>${rows.map((row) => `<tr>${row.children.filter((cell) => local(cell.name) === "tc").map((cell) => `<td>${blocks(cell.children)}</td>`).join("")}</tr>`).join("")}</table>`;
      } else if (["sdt", "sdtContent", "ins", "moveTo", "customXml", "smartTag"].includes(name)) {
        closeTo(0);
        html += blocks(item.children);
      }
    }
    closeTo(0);
    return html;
  }

  const body = child(child(parseXml(files, "word/document.xml"), "document"), "body");
  if (!body) throw new Error("The document is damaged or not supported.");
  return blocks(body.children);
}

export function epubToHtml(bytes: Uint8Array) {
  const files = unpack(bytes);
  if (files["META-INF/encryption.xml"] && files["META-INF/rights.xml"]) throw new Error("This book is copy protected and cannot be read.");
  const root = attribute(all(parseXml(files, "META-INF/container.xml"), "rootfile")[0], "full-path") ?? "";
  const book = parseXml(files, root);
  const folder = root.includes("/") ? root.replace(/[^/]*$/, "") : "";
  const items = new Map(all(book, "item").map((item) => [attribute(item, "id"), attribute(item, "href") ?? ""]));
  const chapters = all(book, "itemref").map((entry) => {
    const href = items.get(attribute(entry, "idref"));
    if (!href) return "";
    const path = decodeURIComponent(new URL(href.split("#")[0], `file:///${folder}`).pathname).slice(1);
    const chapter = files[path];
    if (!chapter) return "";
    const html = new TextDecoder().decode(chapter);
    return /<body[^>]*>([\s\S]*)<\/body>/i.exec(html)?.[1] ?? html;
  });
  const text = chapters.filter(Boolean).join("<hr>");
  if (!text) throw new Error("No readable chapters were found in this book.");
  return text;
}
