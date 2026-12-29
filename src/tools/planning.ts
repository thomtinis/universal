import { Decimal } from "decimal.js";
import { choice, dateTime, lines, splitLines, table, text, type FormTool } from "./tool.ts";

const category = "Everyday utilities";
const MAX_FACTORIAL = 1000;
const MAX_DEPTH = 200;

const constants: Record<string, Decimal> = { pi: Decimal.acos(-1), e: new Decimal(1).exp() };

export function calculate(expression: string, degrees: boolean) {
  const tokens = expression.replaceAll("×", "*").replaceAll("÷", "/").replaceAll("−", "-").match(/\d*\.?\d+(?:e[+-]?\d+)?|\d+\.|[a-z]+\d*|\*\*|\S/gi) ?? [];
  const toRadians = (value: Decimal) => (degrees ? value.times(constants.pi).div(180) : value);
  const fromRadians = (value: Decimal) => (degrees ? value.times(180).div(constants.pi) : value);
  const functions: Record<string, (value: Decimal) => Decimal> = {
    sqrt: (value) => value.sqrt(),
    cbrt: (value) => value.cbrt(),
    abs: (value) => value.abs(),
    round: (value) => value.round(),
    floor: (value) => value.floor(),
    ceil: (value) => value.ceil(),
    ln: (value) => value.ln(),
    log: (value) => value.log(10),
    exp: (value) => value.exp(),
    sin: (value) => toRadians(value).sin(),
    cos: (value) => toRadians(value).cos(),
    tan: (value) => toRadians(value).tan(),
    asin: (value) => fromRadians(value.asin()),
    acos: (value) => fromRadians(value.acos()),
    atan: (value) => fromRadians(value.atan()),
  };
  let at = 0;
  let depth = 0;
  const accept = (...choices: string[]) => (choices.includes(tokens[at]) ? tokens[at++] : undefined);
  const expect = (token: string) => {
    if (!accept(token)) throw new Error(`"${token}" is missing.`);
  };

  function sum(): Decimal {
    if (++depth > MAX_DEPTH) throw new Error("The expression is nested too deeply.");
    let value = product();
    for (let sign; (sign = accept("+", "-")); ) value = sign === "+" ? value.plus(product()) : value.minus(product());
    depth--;
    return value;
  }

  function product(): Decimal {
    let value = signed();
    for (let sign; (sign = accept("*", "/")); ) {
      const next = signed();
      if (sign === "/" && next.isZero()) throw new Error("Division by zero is not possible.");
      value = sign === "*" ? value.times(next) : value.div(next);
    }
    return value;
  }

  function signed(): Decimal {
    let negative = false;
    for (let sign; (sign = accept("+", "-")); ) if (sign === "-") negative = !negative;
    const value = power();
    return negative ? value.neg() : value;
  }

  function power(): Decimal {
    const base = postfix();
    return accept("^", "**") ? base.pow(signed()) : base;
  }

  function postfix() {
    let value = single();
    for (let mark; (mark = accept("!", "%")); ) value = mark === "%" ? value.div(100) : factorial(value);
    return value;
  }

  function factorial(value: Decimal) {
    if (!value.isInteger() || value.lt(0) || value.gt(MAX_FACTORIAL)) throw new Error(`Factorials need a whole number from 0 to ${MAX_FACTORIAL}.`);
    let result = new Decimal(1);
    for (let factor = 2; factor <= value.toNumber(); factor++) result = result.times(factor);
    return result;
  }

  function single(): Decimal {
    const token = tokens[at++];
    if (token === undefined) throw new Error("The expression is not complete.");
    if (token === "(") {
      const value = sum();
      expect(")");
      return value;
    }
    if (/^[\d.]/.test(token)) return new Decimal(token);
    const name = token.toLowerCase();
    if (Object.hasOwn(constants, name)) return constants[name];
    if (!Object.hasOwn(functions, name)) throw new Error(`"${token}" is not known.`);
    expect("(");
    const value = sum();
    expect(")");
    return functions[name](value);
  }

  const result = sum();
  if (at < tokens.length) throw new Error(`"${tokens[at]}" is not expected here.`);
  if (!result.isFinite()) throw new Error("There is no real result.");
  const shown = result.toSignificantDigits(20);
  return (shown.abs().lt("1e-20") ? new Decimal(0) : shown).toSignificantDigits(15).toString();
}

function worldClock({ zones }: Record<string, string>) {
  const now = Temporal.Now.instant();
  const show = (zone: string) => {
    try {
      const time = now.toZonedDateTimeISO(zone);
      const weekday = time.toLocaleString("en", { weekday: "short" });
      return [zone, `${weekday} ${time.toPlainDate()} ${time.toPlainTime().toString({ smallestUnit: "second" })} (UTC${time.offset})`] as const;
    } catch {
      throw new Error(`"${zone}" is not a time zone.`);
    }
  };
  return table(splitLines(zones).map((zone) => zone.trim()).filter(Boolean).map(show));
}

const escapeIcs = (value: string) => value.replace(/[\\;,]/g, "\\$&").replace(/\r?\n/g, "\\n");

function foldIcs(line: string) {
  const parts = [""];
  let size = 0;
  for (const character of line) {
    const bytes = new TextEncoder().encode(character).length;
    if (size + bytes > 74) {
      parts.push(" ");
      size = 1;
    }
    parts[parts.length - 1] += character;
    size += bytes;
  }
  return parts.join("\r\n");
}

export function calendarEvent(values: Record<string, string>) {
  const stamp = (moment: Temporal.Instant) => moment.toString({ smallestUnit: "second" }).replace(/[-:]/g, "");
  const read = (value: string, label: string) => {
    try {
      return Temporal.PlainDateTime.from(value).toZonedDateTime(Temporal.Now.timeZoneId()).toInstant();
    } catch {
      throw new Error(`Enter a date and time for ${label}.`);
    }
  };
  if (!values.title.trim()) throw new Error("Enter a title.");
  const [start, end] = [read(values.start, "Start"), read(values.end, "End")];
  if (Temporal.Instant.compare(start, end) >= 0) throw new Error("The end must be after the start.");
  return [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//UNIVERSAL//Calendar event//EN",
    "BEGIN:VEVENT",
    `UID:${crypto.randomUUID()}`,
    `DTSTAMP:${stamp(Temporal.Now.instant())}`,
    `DTSTART:${stamp(start)}`,
    `DTEND:${stamp(end)}`,
    `SUMMARY:${escapeIcs(values.title)}`,
    ...(values.location ? [`LOCATION:${escapeIcs(values.location)}`] : []),
    ...(values.description ? [`DESCRIPTION:${escapeIcs(values.description)}`] : []),
    "END:VEVENT",
    "END:VCALENDAR",
    "",
  ]
    .map(foldIcs)
    .join("\r\n");
}

const htmlEscapes: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;" };
const escapeHtml = (value: string) => value.replace(/[&<>]/g, (character) => htmlEscapes[character]);

function checklist({ title, items }: Record<string, string>) {
  const entries = splitLines(items).filter((line) => line.trim());
  if (!entries.length) throw new Error("Enter at least one entry.");
  const page = `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>${escapeHtml(title)}</title>
<style>body{font:16px/1.5 "Segoe UI",sans-serif;margin:2cm}ul{list-style:none;padding:0}li{padding:6px 0;break-inside:avoid}li::before{content:"";display:inline-block;width:14px;height:14px;margin-right:12px;border:1.5px solid #000;vertical-align:-2px}</style>
<h1>${escapeHtml(title)}</h1>
<ul>
${entries.map((entry) => `<li>${escapeHtml(entry)}</li>`).join("\n")}
</ul>
</html>
`;
  return {
    text: [title, "", ...entries.map((entry) => `[ ] ${entry}`)].join("\n"),
    file: { name: "checklist.html", bytes: new TextEncoder().encode(page) },
  };
}

const nextHour = Temporal.Now.plainDateTimeISO().round({ smallestUnit: "hour", roundingMode: "ceil" });
const minutes = (value: Temporal.PlainDateTime) => value.toString({ smallestUnit: "minute" });

export const planningTools: FormTool[] = [
  {
    id: "calculator",
    name: "Scientific calculator",
    description: "Calculate with brackets, powers, roots and trigonometry.",
    category,
    keywords: "math",
    note: `Functions: sqrt, cbrt, abs, round, floor, ceil, ln, log, exp, sin, cos, tan, asin, acos, atan. Constants: pi, e. Also: ^ for powers, ! for factorials, % for hundredths.`,
    fields: [text("input", "Expression", "sqrt(2)^2 + sin(30)"), choice("angles", "Angles", ["Degrees", "Radians"])],
    run: ({ input, angles }) => calculate(input, angles === "Degrees"),
  },
  {
    id: "world-clock",
    name: "World clock",
    description: "See the current time in several places.",
    category,
    action: "Refresh",
    fields: [lines("zones", "Time zones, one per line", "Europe/Vienna\nAmerica/New_York\nAsia/Tokyo")],
    run: worldClock,
  },
  {
    id: "calendar-event",
    name: "Calendar event creator",
    description: "Create an ICS file that calendar apps can open.",
    category,
    keywords: "ics ical",
    fileName: "event.ics",
    fields: [
      text("title", "Title", "Meeting"),
      dateTime("start", "Start", minutes(nextHour)),
      dateTime("end", "End", minutes(nextHour.add({ hours: 1 }))),
      text("location", "Place"),
      lines("description", "Description"),
    ],
    run: calendarEvent,
  },
  {
    id: "checklist",
    name: "Printable checklist",
    description: "Turn a list into a page you can open in a browser and print.",
    category,
    fields: [text("title", "Title", "Packing list"), lines("items", "Entries, one per line", "Passport\nCharger\nToothbrush")],
    run: checklist,
  },
];
