import { choice, lines, number, readWhole, table, text, type FormTool } from "./tool.ts";

const category = "Developer";

function toBase64(value: string) {
  let binary = "";
  for (const byte of new TextEncoder().encode(value)) binary += String.fromCharCode(byte);
  return btoa(binary);
}

function fromBase64(value: string) {
  const standard = value.replace(/\s/g, "").replace(/-/g, "+").replace(/_/g, "/");
  try {
    const bytes = Uint8Array.from(atob(standard), (character) => character.charCodeAt(0));
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new Error("This is not Base64 encoded text.");
  }
}

function decodeUrl(value: string) {
  try {
    return decodeURIComponent(value);
  } catch {
    throw new Error("This text contains an incomplete % code.");
  }
}

type RawJson = { rawJSON: (source: string) => unknown };
const keepNumber = (_: string, value: unknown, context?: { source?: string }) =>
  typeof value === "number" && context?.source ? (JSON as unknown as RawJson).rawJSON(context.source) : value;

const indents: Record<string, string | number> = { "2 spaces": 2, "4 spaces": 4, Tabs: "\t", "Smallest size": 0 };

export const formatJson = (value: string, indent: string | number) =>
  JSON.stringify(JSON.parse(value, keepNumber), null, indent);

async function hash({ input, algorithm }: Record<string, string>) {
  const digest = await crypto.subtle.digest(algorithm, new TextEncoder().encode(input));
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

function decodeJwt(token: string) {
  const parts = token.trim().split(".");
  if (parts.length !== 3) throw new Error("A JWT has three parts separated by dots.");
  const [header, payload] = parts.slice(0, 2).map((part) => formatJson(fromBase64(part), 2));
  const claims = JSON.parse(payload);
  const times = Object.entries({ iat: "Issued", nbf: "Valid from", exp: "Expires" })
    .filter(([claim]) => typeof claims?.[claim] === "number")
    .map(([claim, label]) => `${label}: ${toDate(claims[claim] * 1000).toISOString()}`);
  return ["Header", header, "", "Payload", payload, "", ...times, "The signature was not checked."].join("\n");
}

function toDate(milliseconds: number) {
  const result = new Date(milliseconds);
  if (Number.isNaN(result.getTime())) throw new Error("This date is out of range.");
  return result;
}

function unixTime({ input, direction }: Record<string, string>) {
  const trimmed = input.trim();
  if (direction === "Date to timestamp") {
    const parsed = toDate(Date.parse(trimmed)).getTime();
    return table([
      ["Seconds", Math.floor(parsed / 1000)],
      ["Milliseconds", parsed],
    ]);
  }
  if (!/^-?\d+(\.\d+)?$/.test(trimmed)) throw new Error("Enter a timestamp as a number.");
  const moment = toDate(Number(trimmed) * (direction.startsWith("Seconds") ? 1000 : 1));
  return table([
    ["UTC", moment.toISOString()],
    ["Local time", moment.toLocaleString(undefined, { dateStyle: "full", timeStyle: "long" })],
  ]);
}

export function parseInteger(value: string, base: number) {
  const digits = value.trim().toLowerCase().replace(/[\s_]/g, "");
  const negative = digits.startsWith("-");
  const body = negative ? digits.slice(1) : digits;
  if (!body) throw new Error("Enter a number.");
  let result = 0n;
  for (const digit of body) {
    const amount = "0123456789abcdefghijklmnopqrstuvwxyz".indexOf(digit);
    if (amount < 0 || amount >= base) throw new Error(`"${digit}" is not a digit in base ${base}.`);
    result = result * BigInt(base) + BigInt(amount);
  }
  return negative ? -result : result;
}

const escapes: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };

function decodeEntities(value: string) {
  const area = document.createElement("textarea");
  area.innerHTML = value.replace(/</g, "&lt;");
  return area.value;
}

const permissionLetters = (digit: number) => ["r", "w", "x"].map((letter, i) => (digit & (4 >> i) ? letter : "-")).join("");

function permissions(value: string) {
  const input = value.trim();
  const digits = /^[0-7]{3}$/.test(input)
    ? [...input].map(Number)
    : /^([r-][w-][x-]){3}$/.test(input)
      ? input.match(/.{3}/g)!.map((part) => [...part].reduce((sum, letter, i) => sum + (letter === "-" ? 0 : 4 >> i), 0))
      : undefined;
  if (!digits) throw new Error("Enter three digits such as 755, or letters such as rwxr-xr-x.");
  const describe = (digit: number) =>
    ["read", "write", "execute"].filter((_, i) => digit & (4 >> i)).join(", ") || "no access";
  return table([
    ["Number", digits.join("")],
    ["Letters", digits.map(permissionLetters).join("")],
    ["Command", `chmod ${digits.join("")} file`],
    ["Owner", describe(digits[0])],
    ["Group", describe(digits[1])],
    ["Others", describe(digits[2])],
  ]);
}

const versionPattern =
  /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-z-][0-9a-z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-z-][0-9a-z-]*))*))?(?:\+[0-9a-z-]+(?:\.[0-9a-z-]+)*)?$/i;

function parseVersion(value: string) {
  const match = versionPattern.exec(value.trim());
  if (!match) throw new Error(`"${value}" is not a semantic version such as 1.4.0-beta.2.`);
  return { numbers: match.slice(1, 4).map(BigInt), prerelease: match[4]?.split(".") ?? [] };
}

const order = <T>(a: T, b: T) => (a < b ? -1 : a > b ? 1 : 0);

function comparePrerelease(a: string[], b: string[]) {
  if (!a.length || !b.length) return Math.sign(b.length - a.length);
  for (let i = 0; i < Math.min(a.length, b.length); i++) {
    const [aNumeric, bNumeric] = [a[i], b[i]].map((part) => /^\d+$/.test(part));
    const result =
      aNumeric && bNumeric ? order(BigInt(a[i]), BigInt(b[i])) : aNumeric === bNumeric ? order(a[i], b[i]) : aNumeric ? -1 : 1;
    if (result) return result;
  }
  return Math.sign(a.length - b.length);
}

export function compareVersions(first: string, second: string) {
  const [a, b] = [parseVersion(first), parseVersion(second)];
  for (let i = 0; i < 3; i++) if (a.numbers[i] !== b.numbers[i]) return order(a.numbers[i], b.numbers[i]);
  return comparePrerelease(a.prerelease, b.prerelease);
}

const toAddress = (value: number) => [24, 16, 8, 0].map((shift) => (value >>> shift) & 255).join(".");

function subnet(value: string) {
  const match = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\/(\d{1,2})$/.exec(value.trim());
  const [a, b, c, d, prefix] = match?.slice(1).map(Number) ?? [];
  if (!match || Math.max(a, b, c, d) > 255 || prefix > 32) {
    throw new Error("Enter an IPv4 address with a prefix, such as 192.168.1.20/24.");
  }
  const mask = prefix === 0 ? 0 : (-1 << (32 - prefix)) >>> 0;
  const network = (((a << 24) | (b << 16) | (c << 8) | d) & mask) >>> 0;
  const broadcast = (network | ~mask) >>> 0;
  const size = 2 ** (32 - prefix);
  const small = prefix >= 31;
  return table([
    ["Network", `${toAddress(network)}/${prefix}`],
    ["Subnet mask", toAddress(mask)],
    ["Wildcard mask", toAddress(~mask >>> 0)],
    ["First host", toAddress(small ? network : network + 1)],
    ["Last host", toAddress(small ? broadcast : broadcast - 1)],
    ["Broadcast", small ? "none" : toAddress(broadcast)],
    ["Usable hosts", small ? size : size - 2],
  ]);
}

export const developerTools: FormTool[] = [
  {
    id: "base64",
    name: "Base64 encoder and decoder",
    description: "Convert text to Base64 and back.",
    category,
    fields: [lines("input", "Input", "Grüße 👋"), choice("direction", "Direction", ["Encode", "Decode"])],
    run: ({ input, direction }) => (direction === "Encode" ? toBase64(input) : fromBase64(input)),
  },
  {
    id: "url",
    name: "URL encoder and decoder",
    description: "Make text safe for web addresses and back.",
    category,
    fields: [lines("input", "Input", "name=Zoë & co"), choice("direction", "Direction", ["Encode", "Decode"])],
    run: ({ input, direction }) => (direction === "Encode" ? encodeURIComponent(input) : decodeUrl(input)),
  },
  {
    id: "json",
    name: "JSON formatter and validator",
    description: "Check JSON for errors, then indent or shrink it.",
    category,
    note: "Large numbers stay exactly as written. If a name appears twice in an object, only the last one is kept.",
    fields: [lines("input", "JSON", '{"name":"UNIVERSAL","ads":false}'), choice("indent", "Indentation", Object.keys(indents))],
    run: ({ input, indent }) => formatJson(input, indents[indent]),
  },
  {
    id: "hash",
    name: "Hash calculator",
    description: "Calculate SHA checksums of text.",
    category,
    keywords: "sha256 sha512 checksum",
    note: "SHA-1 is only suitable for checking against old checksums, not for security.",
    fields: [lines("input", "Text", "hello"), choice("algorithm", "Algorithm", ["SHA-256", "SHA-384", "SHA-512", "SHA-1"])],
    run: hash,
  },
  {
    id: "jwt",
    name: "JWT decoder",
    description: "Read the header and payload of a JSON Web Token on this computer.",
    category,
    keywords: "token",
    fields: [
      lines("input", "Token", "eyJhbGciOiJIUzI1NiJ9.eyJuYW1lIjoiRXhhbXBsZSIsImV4cCI6MTc2NzIyNTYwMH0.c2lnbmF0dXJl"),
    ],
    run: ({ input }) => decodeJwt(input),
  },
  {
    id: "unix-time",
    name: "Unix timestamp converter",
    description: "Convert timestamps to dates and back.",
    category,
    keywords: "epoch",
    note: "Dates without a time zone are read as local time.",
    fields: [
      text("input", "Input", "1767225600"),
      choice("direction", "Direction", ["Seconds to date", "Milliseconds to date", "Date to timestamp"]),
    ],
    run: unixTime,
  },
  {
    id: "number-base",
    name: "Number base converter",
    description: "Convert whole numbers between binary, decimal, hexadecimal and other bases.",
    category,
    keywords: "hex octal",
    fields: [text("input", "Number", "255"), number("from", "From base", "10"), number("to", "Also show base", "36")],
    run: ({ input, from, to }) => {
      const value = parseInteger(input, readWhole(from, "From base", 2, 36));
      const extra = readWhole(to, "Also show base", 2, 36);
      return table([
        ["Binary", value.toString(2)],
        ["Octal", value.toString(8)],
        ["Decimal", value.toString()],
        ["Hexadecimal", value.toString(16)],
        [`Base ${extra}`, value.toString(extra)],
      ]);
    },
  },
  {
    id: "html-entities",
    name: "HTML entity encoder and decoder",
    description: "Escape special characters for HTML and back.",
    category,
    needsPage: true,
    fields: [lines("input", "Input", '<a href="?a&b">'), choice("direction", "Direction", ["Encode", "Decode"])],
    run: ({ input, direction }) =>
      direction === "Encode" ? input.replace(/[&<>"']/g, (character) => escapes[character]) : decodeEntities(input),
  },
  {
    id: "permissions",
    name: "Unix file permission calculator",
    description: "Convert between numbers such as 755 and letters such as rwxr-xr-x.",
    category,
    keywords: "chmod",
    fields: [text("input", "Permissions", "755")],
    run: ({ input }) => permissions(input),
  },
  {
    id: "semver",
    name: "Semantic version comparison",
    description: "Find out which of two version numbers is newer.",
    category,
    fields: [text("first", "First version", "1.10.0"), text("second", "Second version", "1.9.3")],
    run: ({ first, second }) => {
      const result = compareVersions(first, second);
      return `${first} is ${result === 0 ? "equal in order to" : result > 0 ? "newer than" : "older than"} ${second}`;
    },
  },
  {
    id: "subnet",
    name: "Subnet calculator",
    description: "Work out the network, mask and hosts of an IPv4 range.",
    category,
    keywords: "cidr ip network",
    fields: [text("input", "Address and prefix", "192.168.1.20/24")],
    run: ({ input }) => subnet(input),
  },
];
