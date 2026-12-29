import { marked, type Token, type Tokens } from "marked";

export type Run = { text: string; bold?: boolean; italic?: boolean; mono?: boolean };
export type Block =
  | { kind: "heading"; level: number; runs: Run[] }
  | { kind: "text"; runs: Run[]; indent?: number; marker?: string; quote?: boolean }
  | { kind: "code"; text: string }
  | { kind: "table"; rows: Run[][][] }
  | { kind: "rule" };

type Look = Omit<Run, "text">;

const named: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: "\u00a0", copy: "©", reg: "®", trade: "™", hellip: "…", mdash: "—", ndash: "–", euro: "€" };

export const decodeEntities = (text: string) =>
  text.replace(/&(?:#(\d+)|#x([\da-f]+)|(\w+));/gi, (all, decimal, hex, name) => {
    if (name) return named[name] ?? all;
    const code = decimal ? Number(decimal) : parseInt(hex, 16);
    return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : "\ufffd";
  });

function runs(tokens: readonly Token[] = [], look: Look = {}): Run[] {
  return tokens.flatMap((token): Run[] => {
    const inner = "tokens" in token ? token.tokens : undefined;
    if (token.type === "strong") return runs(inner, { ...look, bold: true });
    if (token.type === "em") return runs(inner, { ...look, italic: true });
    if (token.type === "codespan") return [{ ...look, mono: true, text: decodeEntities(token.text) }];
    if (token.type === "br") return [{ ...look, text: "\n" }];
    if (token.type === "image") return [{ ...look, italic: true, text: `[Picture: ${decodeEntities(token.text) || token.href}]` }];
    if (token.type === "html") return /^<br\s*\/?>/i.test(token.raw) ? [{ ...look, text: "\n" }] : [];
    if (token.type === "link") {
      const label = runs(inner, look);
      const shown = label.map((run) => run.text).join("");
      return shown === token.href || `mailto:${shown}` === token.href ? label : [...label, { ...look, text: ` (${token.href})` }];
    }
    if (inner?.length) return runs(inner, look);
    return [{ ...look, text: decodeEntities(String("text" in token ? token.text : token.raw)).replace(/\s*\n\s*/g, " ") }];
  });
}

function lay(tokens: readonly Token[], indent: number, quote: boolean): Block[] {
  return tokens.flatMap((token): Block[] => {
    switch (token.type) {
      case "heading":
        return [{ kind: "heading", level: token.depth, runs: runs(token.tokens) }];
      case "code":
        return [{ kind: "code", text: token.text }];
      case "hr":
        return [{ kind: "rule" }];
      case "blockquote":
        return lay(token.tokens ?? [], indent, true);
      case "table": {
        const { header, rows } = token as Tokens.Table;
        return [{ kind: "table", rows: [header, ...rows].map((row) => row.map((cell) => runs(cell.tokens))) }];
      }
      case "list": {
        const list = token as Tokens.List;
        return list.items.flatMap((item, index) => {
          const marker = item.task ? (item.checked ? "☑" : "☐") : list.ordered ? `${Number(list.start || 1) + index}.` : "•";
          const [first, ...rest] = item.tokens.filter((part) => part.type !== "space" && part.type !== "checkbox");
          const isText = first && ["text", "paragraph"].includes(first.type);
          const opening: Block = { kind: "text", indent, marker, quote, runs: isText ? runs([first]) : [] };
          return [opening, ...lay(isText || !first ? rest : [first, ...rest], indent + 1, quote)];
        });
      }
      case "paragraph":
      case "text":
        return [{ kind: "text", indent, quote, runs: runs("tokens" in token && token.tokens ? token.tokens : [token]) }];
      default:
        return [];
    }
  });
}

export const markdownBlocks = (source: string) => lay(marked.lexer(source), 0, false);

export const textBlocks = (source: string): Block[] =>
  source
    .replace(/\r\n?/g, "\n")
    .split(/\n{2,}/)
    .map((part) => ({ kind: "text", runs: [{ text: part }] }));
