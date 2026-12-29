import { Validator } from "@cfworker/json-schema";
import { Cron } from "croner";
import cronstrue from "cronstrue";
import { createTwoFilesPatch } from "diff";
import { query } from "json-p3";
import type { Plugin } from "prettier";
import { format as formatSql, supportedDialects, type SqlLanguage } from "sql-formatter";
import { formatXml, parseExactJson } from "./data.ts";
import { randomBelow } from "./random.ts";
import { decodeText, pickedFile, readBytes, textInput } from "./textFiles.ts";
import { check, choice, file, lines, number, readWhole, splitLines, text, type FormTool, type Output } from "./tool.ts";

const category = "Developer";
const MAX_MATCHES = 10_000;
const HEX_PAGE = 4096;

function testRegex({ pattern, flags, input, replacement }: Record<string, string>): Output {
  const expression = new RegExp(pattern, [...new Set(flags + "g")].join(""));
  const matches = [];
  for (const match of input.matchAll(expression)) {
    matches.push(match);
    if (matches.length === MAX_MATCHES) break;
  }
  const describe = (match: RegExpExecArray, index: number) => {
    const groups = match.slice(1).map((group, i) => `   group ${i + 1}: ${group ?? "not matched"}`);
    return [`${index + 1}. at ${match.index}: ${match[0]}`, ...groups].join("\n");
  };
  const list = matches.map(describe).join("\n") || "No match.";
  return {
    text: replacement ? `${list}\n\nAfter replacing:\n${input.replace(expression, replacement)}` : list,
    notice: `${matches.length === MAX_MATCHES ? "At least " : ""}${matches.length} matches.`,
    marks: { text: input, ranges: matches.map((match) => [match.index, match.index + match[0].length] as const) },
  };
}

async function compareTexts(values: Record<string, string>, picked: Record<string, readonly File[]>) {
  const read = async (id: string) => (picked[`${id}File`]?.[0] ? decodeText(await readBytes(picked[`${id}File`][0])) : values[id]);
  const [first, second] = [await read("first"), await read("second")];
  if (first === second) return "Both texts are the same.";
  const patch = createTwoFilesPatch("first", "second", first, second, "", "", {
    context: 3,
    ignoreWhitespace: values.spaces === "yes",
  });
  return patch.split("\n").slice(1).join("\n");
}

function explainCron({ input }: Record<string, string>) {
  const job = new Cron(input.trim(), { paused: true });
  const runs = job.nextRuns(5).map((run) => run.toLocaleString(undefined, { dateStyle: "full", timeStyle: "medium" }));
  return [cronstrue.toString(input.trim()), "", "Next runs, local time:", ...(runs.length ? runs : ["none"])].join("\n");
}

const parsers: Record<string, string> = { HTML: "html", CSS: "css", JavaScript: "babel", TypeScript: "babel-ts" };

async function prettify(source: string, language: string, tabWidth: number) {
  const [{ format }, babel, estree, html, css] = await Promise.all([
    import("prettier/standalone"),
    import("prettier/plugins/babel"),
    import("prettier/plugins/estree"),
    import("prettier/plugins/html"),
    import("prettier/plugins/postcss"),
  ]);
  const plugins = [babel, estree, html, css] as unknown as Plugin[];
  return format(source, { parser: parsers[language], plugins, tabWidth });
}

export const minifyCss = (source: string) =>
  source
    .replace(/("(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\]|\\[\s\S])*')|\/\*[\s\S]*?\*\/|\s+/g, (part, quoted) => quoted ?? " ")
    .replace(/("(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\]|\\[\s\S])*')|\s*([{};,])\s*/g, (_, quoted, mark) => quoted ?? mark)
    .replace(/("(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\]|\\[\s\S])*')|;}/g, (_, quoted) => quoted ?? "}")
    .trim();

export const minifyHtml = (source: string) =>
  source
    .replace(/<(pre|textarea|script|style)\b[\s\S]*?<\/\1\s*>|<!--(?!\[if)[\s\S]*?-->|<[^>]+>|\s+/gi, (part) =>
      part.startsWith("<!--") ? "" : /^\s/.test(part) ? " " : part,
    )
    .trim();

async function minifyScript(source: string) {
  const { minify } = await import("terser");
  return (await minify(source)).code ?? "";
}

async function minifySource({ language, ...values }: Record<string, string>, picked: Record<string, readonly File[]>): Promise<Output> {
  const source = await textInput(values, picked);
  const result = language === "CSS" ? minifyCss(source) : language === "HTML" ? minifyHtml(source) : await minifyScript(source);
  return { text: result, notice: `${source.length} characters became ${result.length}.` };
}

function queryJson({ input, path }: Record<string, string>) {
  const nodes = query(path, parseExactJson(input) as never);
  return nodes.map((node) => `${node.normalizedPath()}\n${JSON.stringify(node.value, null, 2)}`).join("\n\n") || "Nothing matches this path.";
}

function validateSchema({ input, schema }: Record<string, string>) {
  const { valid, errors } = new Validator(JSON.parse(schema), "2020-12", false).validate(JSON.parse(input));
  if (valid) return "The JSON matches the schema.";
  return ["The JSON does not match the schema.", ...errors.map((error) => `${error.instanceLocation}: ${error.error}`)].join("\n");
}

const typeName = (key: string) => {
  const name = key.replace(/(?:^|[^\p{L}\p{N}]+)(\p{L}|\p{N})/gu, (_, letter) => letter.toUpperCase()).replace(/[^\p{L}\p{N}]/gu, "");
  return /^\p{L}/u.test(name) ? name : `Type${name}`;
};
const propertyName = (key: string) => (/^[\p{L}_$][\p{L}\p{N}_$]*$/u.test(key) ? key : JSON.stringify(key));

export function typesFromJson(value: unknown, rootName: string) {
  const declarations = new Map<string, string>();

  function objectType(records: Record<string, unknown>[], suggested: string) {
    const keys = [...new Set(records.flatMap((record) => Object.keys(record)))];
    const properties = keys.map((key) => {
      const present = records.filter((record) => Object.hasOwn(record, key));
      const optional = present.length < records.length ? "?" : "";
      return `  ${propertyName(key)}${optional}: ${unionType(present.map((record) => record[key]), typeName(key))};`;
    });
    const body = `{\n${properties.join("\n")}\n}`;
    let name = suggested;
    for (let copy = 2; declarations.has(name) && declarations.get(name) !== body; copy++) name = `${suggested}${copy}`;
    declarations.set(name, body);
    return name;
  }

  function unionType(values: unknown[], name: string): string {
    const lists = values.filter(Array.isArray);
    const records = values.filter((part) => typeof part === "object" && part !== null && !Array.isArray(part));
    const simple = values.filter((part) => part === null || typeof part !== "object").map((part) => (part === null ? "null" : typeof part));
    const parts: string[] = [...new Set(simple)];
    if (records.length) parts.unshift(objectType(records as Record<string, unknown>[], name));
    if (lists.length) {
      const inner = lists.flat();
      const type = inner.length ? unionType(inner, name.endsWith("s") ? name.slice(0, -1) : `${name}Item`) : "unknown";
      parts.unshift(type.includes(" ") ? `(${type})[]` : `${type}[]`);
    }
    return parts.join(" | ");
  }

  const root = unionType([value], typeName(rootName));
  const blocks = [...declarations].reverse().map(([name, body]) => `export type ${name} = ${body};`);
  return (declarations.has(root) ? blocks : [`export type ${typeName(rootName)} = ${root};`, ...blocks]).join("\n\n");
}

async function hexDump(source: File, page: number) {
  const start = (page - 1) * HEX_PAGE;
  if (start >= Math.max(source.size, 1)) throw new Error("This page is past the end of the file.");
  const bytes = new Uint8Array(await source.slice(start, start + HEX_PAGE).arrayBuffer());
  const rows = [];
  for (let at = 0; at < bytes.length; at += 16) {
    const row = [...bytes.slice(at, at + 16)];
    const hex = row.map((byte) => byte.toString(16).padStart(2, "0")).join(" ");
    const readable = row.map((byte) => (byte > 31 && byte < 127 ? String.fromCharCode(byte) : ".")).join("");
    rows.push(`${(start + at).toString(16).padStart(8, "0")}  ${hex.padEnd(47)}  ${readable}`);
  }
  const pages = Math.max(1, Math.ceil(source.size / HEX_PAGE));
  return { text: rows.join("\n") || "The file is empty.", notice: `Page ${page} of ${pages}, ${source.size} bytes in total.` };
}

const pick = (items: string) => {
  const all = items.split(" ");
  return all[randomBelow(all.length)];
};
const firstName = () => pick("Anna Ben Chloe David Elif Felix Grace Hugo Ines Jonas Kira Liam Mila Noah Olga Paul Rosa Sami Tara Yuki");
const lastName = () => pick("Adler Brown Costa Dubois Eriksen Fischer Garcia Haddad Ito Jansen Kim Lopez Moreau Novak Okafor Patel Rossi Silva Tran Weber");
const mockValues: Record<string, () => string | number | boolean> = {
  name: () => `${firstName()} ${lastName()}`,
  email: () => `${firstName()}.${lastName()}${randomBelow(1000)}@example.com`.toLowerCase(),
  city: () => pick("Vienna Berlin Paris Madrid Rome Oslo Lisbon Prague Dublin Athens Tokyo Toronto Lima Nairobi Sydney"),
  number: () => randomBelow(1000),
  price: () => randomBelow(100_000) / 100,
  boolean: () => randomBelow(2) === 1,
  date: () => Temporal.PlainDate.from("2000-01-01").add({ days: randomBelow(10_000) }).toString(),
  uuid: () => crypto.randomUUID(),
};

function mockData({ columns, count, format }: Record<string, string>) {
  const definitions = splitLines(columns)
    .filter((line) => line.trim())
    .map((line) => {
      const [name, type = name] = line.split(":").map((part) => part.trim());
      if (type !== "id" && !Object.hasOwn(mockValues, type)) throw new Error(`"${type}" is not one of: id, ${Object.keys(mockValues).join(", ")}.`);
      return { name, type };
    });
  const rows = Array.from({ length: readWhole(count, "Rows", 1, 100_000) }, (_, index) =>
    definitions.map(({ name, type }) => [name, type === "id" ? index + 1 : mockValues[type]()] as const),
  );
  if (format === "JSON") return JSON.stringify(rows.map((row) => Object.fromEntries(row)), null, 2);
  const quote = (value: unknown) => (/[",\n]/.test(String(value)) ? `"${String(value).replaceAll('"', '""')}"` : String(value));
  return [definitions.map(({ name }) => quote(name)), ...rows.map((row) => row.map(([, value]) => quote(value)))].map((row) => row.join(",")).join("\n");
}

const optionalFile = file("file", "Or choose a file");

export const codeTools: FormTool[] = [
  {
    id: "regex",
    name: "Regular expression tester",
    description: "Test a pattern, see every match and try a replacement.",
    category,
    keywords: "regexp",
    seconds: 3,
    note: "Uses JavaScript rules. Patterns that take longer than 3 seconds are stopped.",
    fields: [
      text("pattern", "Pattern", "(\\w+)@(\\w+)"),
      text("flags", "Flags", "i"),
      lines("input", "Text", "anna@example, ben@test"),
      text("replacement", "Replace with"),
    ],
    run: testRegex,
  },
  {
    id: "diff",
    name: "Text and file diff",
    description: "Compare two texts or files line by line.",
    category,
    keywords: "compare",
    fields: [
      lines("first", "First text", "one\ntwo\nthree"),
      file("firstFile", "Or choose the first file"),
      lines("second", "Second text", "one\n2\nthree"),
      file("secondFile", "Or choose the second file"),
      check("spaces", "Ignore changes in spaces"),
    ],
    run: compareTexts,
  },
  {
    id: "cron",
    name: "Cron expression explainer",
    description: "Read a cron schedule in plain words and see its next runs.",
    category,
    keywords: "schedule",
    fields: [text("input", "Expression", "30 8 * * 1-5")],
    run: explainCron,
  },
  {
    id: "sql",
    name: "SQL formatter",
    description: "Indent SQL and make it readable.",
    category,
    fields: [
      lines("input", "SQL", "select name, count(*) from users where active = 1 group by name"),
      choice("dialect", "Dialect", supportedDialects, "sql"),
      check("upper", "Uppercase keywords", true),
    ],
    run: ({ input, dialect, upper }) =>
      formatSql(input, { language: dialect as SqlLanguage, keywordCase: upper ? "upper" : "preserve" }),
  },
  {
    id: "xml",
    name: "XML formatter",
    description: "Check XML for errors and indent it.",
    category,
    note: "Spaces between tags and text can change.",
    fields: [lines("input", "XML", "<a><b>1</b><c/></a>"), optionalFile],
    run: async (values, picked) => formatXml(await textInput(values, picked)),
  },
  {
    id: "code-format",
    name: "HTML, CSS and JavaScript formatter",
    description: "Tidy HTML, CSS, JavaScript and TypeScript.",
    category,
    keywords: "beautify prettier",
    seconds: 20,
    fields: [
      lines("input", "Code", "<ul><li>One</li><li>Two</li></ul>"),
      optionalFile,
      choice("language", "Language", Object.keys(parsers)),
      number("indent", "Spaces per level", "2"),
    ],
    run: async (values, picked) =>
      prettify(await textInput(values, picked), values.language, readWhole(values.indent, "Spaces per level", 1, 8)),
  },
  {
    id: "minify",
    name: "CSS, JavaScript and HTML minifier",
    description: "Make web files smaller by removing spaces and comments.",
    category,
    seconds: 30,
    fields: [
      lines("input", "Code", "body {\n  color: red; /* note */\n}"),
      optionalFile,
      choice("language", "Language", ["CSS", "JavaScript", "HTML"]),
    ],
    run: minifySource,
  },
  {
    id: "json-path",
    name: "JSON path tester",
    description: "Find values in JSON with a JSONPath query.",
    category,
    keywords: "jsonpath query",
    fields: [lines("input", "JSON", '{"items":[{"name":"a","price":5},{"name":"b","price":12}]}'), text("path", "Path", "$.items[?@.price > 10].name")],
    run: queryJson,
  },
  {
    id: "json-schema",
    name: "JSON Schema validator",
    description: "Check whether JSON follows a schema.",
    category,
    note: "Uses draft 2020-12. Schemas on the web are not downloaded.",
    fields: [
      lines("input", "JSON", '{"age": 30}'),
      lines("schema", "Schema", '{"type":"object","required":["age"],"properties":{"age":{"type":"integer","minimum":0}}}'),
    ],
    run: validateSchema,
  },
  {
    id: "json-types",
    name: "TypeScript types from JSON",
    description: "Create TypeScript types that describe your JSON.",
    category,
    fields: [lines("input", "JSON", '{"id":1,"tags":["a"],"owner":{"name":"Anna"}}'), text("name", "Type name", "Root")],
    run: ({ input, name }) => typesFromJson(JSON.parse(input), name),
  },
  {
    id: "hex",
    name: "Hex viewer",
    description: "Look at the raw bytes of any file.",
    category,
    keywords: "binary",
    action: "Show",
    fields: [file("file", "File"), number("page", "Page", "1")],
    run: ({ page }, picked) => hexDump(pickedFile(picked), readWhole(page, "Page", 1, Number.MAX_SAFE_INTEGER)),
  },
  {
    id: "mock-data",
    name: "Mock data generator",
    description: "Create realistic test data as CSV or JSON.",
    category,
    keywords: "fake sample",
    action: "Generate",
    note: `Write one column per line as name: type. Types: id, ${Object.keys(mockValues).join(", ")}.`,
    fields: [
      lines("columns", "Columns", "id: id\nname: name\nemail: email\ncity: city"),
      number("count", "Rows", "10"),
      choice("format", "Format", ["CSV", "JSON"]),
    ],
    run: mockData,
  },
];
