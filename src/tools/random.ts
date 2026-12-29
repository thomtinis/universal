import { check, choice, lines, number, readWhole, splitLines, type FormTool } from "./tool.ts";

const category = "Everyday utilities";
const RANGE = 2 ** 32;

export function randomBelow(limit: number) {
  const usable = RANGE - (RANGE % limit);
  const draw = new Uint32Array(1);
  do crypto.getRandomValues(draw);
  while (draw[0] >= usable);
  return draw[0] % limit;
}

export function shuffle<T>(items: readonly T[]) {
  const result = [...items];
  for (let last = result.length - 1; last > 0; last--) {
    const other = randomBelow(last + 1);
    [result[last], result[other]] = [result[other], result[last]];
  }
  return result;
}

const repeat = (count: number, make: () => string) => Array.from({ length: count }, make).join("\n");

const characterSets: Record<string, string> = {
  lower: "abcdefghijklmnopqrstuvwxyz",
  upper: "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
  digits: "0123456789",
  symbols: "!#$%&()*+,-./:;<=>?@[]^_{|}~",
};

function password(values: Record<string, string>) {
  const sets = Object.keys(characterSets)
    .filter((name) => values[name])
    .map((name) => (values.clear ? characterSets[name].replace(/[lIO01|]/g, "") : characterSets[name]));
  if (!sets.length) throw new Error("Choose at least one kind of character.");
  const length = readWhole(values.length, "Length", 8, 256);
  const all = sets.join("");
  let result: string;
  do result = Array.from({ length }, () => all[randomBelow(all.length)]).join("");
  while (!sets.every((set) => [...result].some((character) => set.includes(character))));
  return result;
}

function randomNumbers(values: Record<string, string>) {
  const safe = Number.MAX_SAFE_INTEGER;
  const min = readWhole(values.min, "Smallest", -safe, safe);
  const max = readWhole(values.max, "Largest", min, safe);
  const size = max - min + 1;
  if (size > RANGE) throw new Error("The range can hold at most 4294967296 numbers.");
  return repeat(readWhole(values.count, "How many", 1, 10_000), () => String(min + randomBelow(size)));
}

const loremWords =
  "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua enim ad minim veniam quis nostrud exercitation ullamco laboris nisi aliquip ex ea commodo consequat duis aute irure in reprehenderit voluptate velit esse cillum fugiat nulla pariatur".split(
    " ",
  );

function loremSentence() {
  const words = Array.from({ length: 6 + randomBelow(9) }, () => loremWords[randomBelow(loremWords.length)]);
  return words[0][0].toUpperCase() + words.join(" ").slice(1) + ".";
}

export const randomTools: FormTool[] = [
  {
    id: "password",
    name: "Password generator",
    description: "Create a strong random password on this computer.",
    category,
    action: "Generate",
    fields: [
      number("length", "Length", "20"),
      check("lower", "Lowercase letters", true),
      check("upper", "Uppercase letters", true),
      check("digits", "Digits", true),
      check("symbols", "Symbols", true),
      check("clear", "Avoid characters that look alike"),
    ],
    run: password,
  },
  {
    id: "random-number",
    name: "Random number generator",
    description: "Draw random whole numbers from a range.",
    category,
    action: "Generate",
    fields: [number("min", "Smallest", "1"), number("max", "Largest", "100"), number("count", "How many", "1")],
    run: randomNumbers,
  },
  {
    id: "uuid",
    name: "UUID generator",
    description: "Create random version 4 identifiers.",
    category,
    action: "Generate",
    fields: [number("count", "How many", "5")],
    run: ({ count }) => repeat(readWhole(count, "How many", 1, 10_000), () => crypto.randomUUID()),
  },
  {
    id: "picker",
    name: "Random picker and shuffler",
    description: "Pick random entries from a list or shuffle all of them.",
    category,
    action: "Pick",
    fields: [
      lines("input", "Entries, one per line", "Anna\nBen\nChris\nDana"),
      choice("mode", "Mode", ["Pick", "Shuffle all"]),
      number("count", "How many to pick", "1"),
    ],
    run: ({ input, mode, count }) => {
      const entries = splitLines(input).filter((line) => line.trim());
      if (!entries.length) throw new Error("Enter at least one entry.");
      const amount = mode === "Pick" ? readWhole(count, "How many to pick", 1, entries.length) : entries.length;
      return shuffle(entries).slice(0, amount).join("\n");
    },
  },
  {
    id: "lorem",
    name: "Lorem ipsum generator",
    description: "Create placeholder paragraphs for layouts.",
    category: "Developer",
    action: "Generate",
    fields: [number("count", "Paragraphs", "3")],
    run: ({ count }) =>
      Array.from({ length: readWhole(count, "Paragraphs", 1, 200) }, () =>
        Array.from({ length: 4 + randomBelow(4) }, loremSentence).join(" "),
      ).join("\n\n"),
  },
];
