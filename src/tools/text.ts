import { check, choice, lines, readWhole, splitLines, table, text, number, type FormTool } from "./tool.ts";

const category = "Everyday utilities";
const sample = "The quick brown fox jumps over the lazy dog.";

const capitalize = (word: string) => word.charAt(0).toUpperCase() + word.slice(1).toLowerCase();
const identifierWords = (line: string) =>
  line.normalize("NFC").match(/\p{Lu}?\p{Ll}+|\p{Lu}+(?!\p{Ll})|\p{Lo}+|\p{N}+/gu) ?? [];
const joinWords = (separator: string, change: (word: string, index: number) => string) => (value: string) =>
  splitLines(value)
    .map((line) => identifierWords(line).map(change).join(separator))
    .join("\n");

const cases: Record<string, (value: string) => string> = {
  UPPERCASE: (value) => value.toUpperCase(),
  lowercase: (value) => value.toLowerCase(),
  "Title Case": (value) => value.replace(/[\p{L}\p{M}\p{N}'’]+/gu, capitalize),
  "Sentence case": (value) =>
    value.toLowerCase().replace(/(^|[.!?]\s+|\n\s*)(\p{L})/gu, (_, before, letter) => before + letter.toUpperCase()),
  camelCase: joinWords("", (word, index) => (index ? capitalize(word) : word.toLowerCase())),
  PascalCase: joinWords("", capitalize),
  snake_case: joinWords("_", (word) => word.toLowerCase()),
  "kebab-case": joinWords("-", (word) => word.toLowerCase()),
  CONSTANT_CASE: joinWords("_", (word) => word.toUpperCase()),
};

const segment = (value: string, granularity: "grapheme" | "word" | "sentence") => [
  ...new Intl.Segmenter(undefined, { granularity }).segment(value),
];

function statistics(value: string) {
  const words = segment(value, "word").filter((part) => part.isWordLike).length;
  const minutes = words / 200;
  return table([
    ["Words", words],
    ["Characters", segment(value, "grapheme").length],
    ["Characters without spaces", segment(value.replace(/\s/g, ""), "grapheme").length],
    ["Sentences", segment(value, "sentence").filter((part) => part.segment.trim()).length],
    ["Paragraphs", value.split(/(?:\r?\n\s*){2,}/).filter((part) => part.trim()).length],
    ["Lines", value ? splitLines(value).length : 0],
    ["Bytes in UTF-8", new TextEncoder().encode(value).length],
    ["Reading time", minutes < 1 ? `${Math.ceil(minutes * 60)} seconds` : `${Math.ceil(minutes)} minutes`],
  ]);
}

function sortLines({ input, order, ignoreCase }: Record<string, string>) {
  const collator = new Intl.Collator(undefined, {
    numeric: order.startsWith("Numbers"),
    sensitivity: ignoreCase ? "accent" : "variant",
  });
  const sorted = splitLines(input).sort((a, b) =>
    order === "Shortest first" ? a.length - b.length || collator.compare(a, b) : collator.compare(a, b),
  );
  return (order === "Z to A" ? sorted.reverse() : sorted).join("\n");
}

function removeDuplicates({ input, ignoreCase }: Record<string, string>) {
  const seen = new Set<string>();
  return splitLines(input)
    .filter((line) => {
      const key = ignoreCase ? line.toLowerCase() : line;
      return !seen.has(key) && seen.add(key);
    })
    .join("\n");
}

function cleanSpaces({ input, blankLines }: Record<string, string>) {
  const cleaned = splitLines(input).map((line) => line.replace(/\s+/g, " ").trim());
  return (blankLines ? cleaned.filter(Boolean) : cleaned).join("\n");
}

function decorate({ input, prefix, suffix, numbers, first }: Record<string, string>) {
  const start = readWhole(first, "First number", 0, 1_000_000_000);
  const all = splitLines(input);
  const width = String(start + all.length - 1).length;
  return all
    .map((line, index) => (numbers ? `${String(start + index).padStart(width)}. ` : "") + prefix + line + suffix)
    .join("\n");
}

function extract({ input, what }: Record<string, string>) {
  const pattern =
    what === "Links" ? /\bhttps?:\/\/[^\s<>"']+[^\s<>"'.,;:!?)\]}]/giu : /[\p{L}\p{N}._%+-]+@[\p{L}\p{N}-]+(?:\.[\p{L}\p{N}-]+)+/giu;
  return [...new Set(input.match(pattern) ?? [])].join("\n") || "Nothing found.";
}

export const slug = (value: string) =>
  value
    .toLowerCase()
    .replace(/ß/g, "ss")
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .replace(/^-|-$/g, "");

const morseLetters =
  "a.- b-... c-.-. d-.. e. f..-. g--. h.... i.. j.--- k-.- l.-.. m-- n-. o--- p.--. q--.- r.-. s... t- u..- v...- w.-- x-..- y-.-- z--.. 0----- 1.---- 2..--- 3...-- 4....- 5..... 6-.... 7--... 8---.. 9----. ?..--.. !-.-.-- ,--..-- /-..-. @.--.-. =-...- +.-.-. :---... '.----. (-.--. )-.--.-";
const morse = new Map(morseLetters.split(" ").map((entry) => [entry[0], entry.slice(1)]));
morse.set(".", ".-.-.-").set("-", "-....-").set('"', ".-..-.");
const letters = new Map([...morse].map(([letter, code]) => [code, letter]));

function lookUp(map: Map<string, string>, key: string) {
  const found = map.get(key);
  if (found === undefined) throw new Error(`"${key}" has no Morse code equivalent.`);
  return found;
}

function translateMorse({ input, direction }: Record<string, string>) {
  const words = input.trim().toLowerCase();
  if (!words) return "";
  return direction === "Text to Morse"
    ? words
        .split(/\s+/)
        .map((word) => [...word].map((letter) => lookUp(morse, letter)).join(" "))
        .join(" / ")
    : words
        .split(/\s*\/\s*|\s*\n\s*/)
        .map((word) =>
          word
            .split(/\s+/)
            .map((code) => lookUp(letters, code))
            .join(""),
        )
        .join(" ");
}

export const textTools: FormTool[] = [
  {
    id: "text-case",
    name: "Text case converter",
    description: "Change text to uppercase, title case, camelCase and more.",
    category,
    fields: [lines("input", "Text", sample), choice("style", "Style", Object.keys(cases))],
    run: ({ input, style }) => cases[style](input),
  },
  {
    id: "text-statistics",
    name: "Word and character counter",
    description: "Count words, characters, sentences and lines, and estimate reading time.",
    category,
    keywords: "text statistics",
    note: "Reading time assumes 200 words per minute.",
    fields: [lines("input", "Text", sample)],
    run: ({ input }) => statistics(input),
  },
  {
    id: "sort-lines",
    name: "Sort lines",
    description: "Sort lines by letter, number or length.",
    category,
    fields: [
      lines("input", "Lines", "pear\napple\nitem 10\nitem 2"),
      choice("order", "Order", ["A to Z", "Z to A", "Numbers in natural order", "Shortest first"]),
      check("ignoreCase", "Ignore upper and lower case", true),
    ],
    run: sortLines,
  },
  {
    id: "duplicate-lines",
    name: "Remove duplicate lines",
    description: "Keep the first copy of each line.",
    category,
    fields: [lines("input", "Lines", "apple\npear\napple"), check("ignoreCase", "Ignore upper and lower case")],
    run: removeDuplicates,
  },
  {
    id: "clean-spaces",
    name: "Remove extra spaces",
    description: "Collapse repeated spaces and remove blank lines.",
    category,
    fields: [lines("input", "Text", "Too   many    spaces\n\nhere"), check("blankLines", "Remove blank lines", true)],
    run: cleanSpaces,
  },
  {
    id: "decorate-lines",
    name: "Add prefixes, suffixes or numbers",
    description: "Add text or line numbers to every line.",
    category,
    fields: [
      lines("input", "Lines", "first\nsecond"),
      text("prefix", "Before each line", "- "),
      text("suffix", "After each line"),
      check("numbers", "Add line numbers"),
      number("first", "First number", "1"),
    ],
    run: decorate,
  },
  {
    id: "extract",
    name: "Extract emails and links",
    description: "Find email addresses or web links in your own text.",
    category,
    fields: [
      lines("input", "Text", "Write to hello@example.com or visit https://example.com/help."),
      choice("what", "Find", ["Email addresses", "Links"]),
    ],
    run: extract,
  },
  {
    id: "slug",
    name: "Slug generator",
    description: "Turn a title into a short text for web addresses.",
    category,
    fields: [text("input", "Title", "Crème brûlée: a simple recipe!")],
    run: ({ input }) => slug(input),
  },
  {
    id: "morse",
    name: "Morse code translator",
    description: "Translate text to Morse code and back.",
    category,
    note: "Separate letters with a space and words with a slash.",
    fields: [
      lines("input", "Input", "SOS help"),
      choice("direction", "Direction", ["Text to Morse", "Morse to text"]),
    ],
    run: translateMorse,
  },
];
