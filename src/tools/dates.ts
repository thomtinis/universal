import { choice, date, dateTime, lines, number, readWhole, splitLines, table, type FormTool } from "./tool.ts";

const category = "Everyday utilities";
const today = Temporal.Now.plainDateISO().toString();
const now = Temporal.Now.plainDateTimeISO().toString({ smallestUnit: "minute" });
const zones = ["UTC", ...Intl.supportedValuesOf("timeZone").filter((zone) => zone !== "UTC")];
const MAX_WORKDAY_SPAN = 200_000;

function readDate(value: string, label: string) {
  try {
    return Temporal.PlainDate.from(value);
  } catch {
    throw new Error(`Enter a date for ${label}.`);
  }
}

const plural = (count: number, unit: string) => `${count} ${unit}${Math.abs(count) === 1 ? "" : "s"}`;
const weekday = (day: Temporal.PlainDate) => day.toLocaleString("en", { weekday: "long" });
const spell = (length: Temporal.Duration) =>
  `${plural(length.years, "year")}, ${plural(length.months, "month")}, ${plural(length.days, "day")}`;

function between({ start, end }: Record<string, string>) {
  const [first, last] = [readDate(start, "Start"), readDate(end, "End")];
  const days = first.until(last).days;
  return table([
    ["Days", days],
    ["Weeks and days", `${plural(Math.trunc(days / 7), "week")}, ${plural(days % 7, "day")}`],
    ["Calendar", spell(first.until(last, { largestUnit: "year" }))],
  ]);
}

function shiftDate(values: Record<string, string>) {
  const start = readDate(values.start, "Start");
  const read = (unit: string) => readWhole(values[unit], unit, 0, 100_000);
  const length = { years: read("years"), months: read("months"), weeks: read("weeks"), days: read("days") };
  const result = values.direction === "Add" ? start.add(length) : start.subtract(length);
  return `${result}, ${weekday(result)}`;
}

export function countWorkingDays(first: Temporal.PlainDate, last: Temporal.PlainDate, holidays: ReadonlySet<string>) {
  const span = first.until(last).days;
  if (span < 0) throw new Error("The end must not be before the start.");
  if (span > MAX_WORKDAY_SPAN) throw new Error("The dates are too far apart.");
  let count = 0;
  for (let day = first; Temporal.PlainDate.compare(day, last) <= 0; day = day.add({ days: 1 })) {
    if (day.dayOfWeek < 6 && !holidays.has(day.toString())) count++;
  }
  return count;
}

function age({ born, on }: Record<string, string>) {
  const [birth, day] = [readDate(born, "Date of birth"), readDate(on, "Age on")];
  if (Temporal.PlainDate.compare(birth, day) > 0) throw new Error("The date of birth is after the other date.");
  const length = birth.until(day, { largestUnit: "year" });
  const next = birth.add({ years: length.years + 1 });
  return table([
    ["Age", spell(length)],
    ["Days lived", birth.until(day).days],
    ["Next birthday", `${next}, ${weekday(next)}, in ${plural(day.until(next).days, "day")}`],
  ]);
}

function convertZone({ moment, from, to }: Record<string, string>) {
  let source;
  try {
    source = Temporal.PlainDateTime.from(moment).toZonedDateTime(from);
  } catch {
    throw new Error("Enter a date and time.");
  }
  const show = (value: Temporal.ZonedDateTime) =>
    `${value.toPlainDate()} ${value.toPlainTime().toString({ smallestUnit: "minute" })} (UTC${value.offset})`;
  return table([
    [from, show(source)],
    [to, show(source.withTimeZone(to))],
  ]);
}

export const dateTools: FormTool[] = [
  {
    id: "days-between",
    name: "Days between two dates",
    description: "Count the days, weeks and months between two dates.",
    category,
    note: "The start date itself is not counted.",
    fields: [date("start", "Start", today), date("end", "End", today)],
    run: between,
  },
  {
    id: "shift-date",
    name: "Add or subtract time from a date",
    description: "Find the date some days, weeks, months or years away.",
    category,
    note: "If the day does not exist in the new month, the last day of that month is used.",
    fields: [
      date("start", "Start", today),
      choice("direction", "Direction", ["Add", "Subtract"]),
      number("years", "Years", "0"),
      number("months", "Months", "0"),
      number("weeks", "Weeks", "0"),
      number("days", "Days", "30"),
    ],
    run: shiftDate,
  },
  {
    id: "working-days",
    name: "Working day calculator",
    description: "Count Monday to Friday, leaving out your own holidays.",
    category,
    note: "Both the start and the end date are counted.",
    fields: [
      date("start", "Start", today),
      date("end", "End", today),
      lines("holidays", "Holidays, one per line, such as 2026-12-25"),
    ],
    run: ({ start, end, holidays }) => {
      const free = splitLines(holidays)
        .filter((line) => line.trim())
        .map((line) => readDate(line.trim(), `holiday "${line.trim()}"`).toString());
      return plural(countWorkingDays(readDate(start, "Start"), readDate(end, "End"), new Set(free)), "working day");
    },
  },
  {
    id: "age",
    name: "Age calculator",
    description: "Work out an exact age and the next birthday.",
    category,
    fields: [date("born", "Date of birth", "2000-01-01"), date("on", "Age on", today)],
    run: age,
  },
  {
    id: "time-zone",
    name: "Time zone converter",
    description: "Convert a date and time between time zones, including daylight saving time.",
    category,
    keywords: "clock world",
    fields: [
      dateTime("moment", "Date and time", now),
      choice("from", "From", zones, Temporal.Now.timeZoneId()),
      choice("to", "To", zones),
    ],
    run: convertZone,
  },
  {
    id: "week-number",
    name: "Week number lookup",
    description: "Find the ISO week number of a date.",
    category,
    keywords: "iso calendar",
    fields: [date("day", "Date", today)],
    run: ({ day }) => {
      const value = readDate(day, "Date");
      const monday = value.subtract({ days: value.dayOfWeek - 1 });
      return table([
        ["ISO week", `${value.yearOfWeek}-W${String(value.weekOfYear).padStart(2, "0")}`],
        ["Week runs", `${monday} to ${monday.add({ days: 6 })}`],
        ["Weekday", weekday(value)],
        ["Day of the year", value.dayOfYear],
      ]);
    },
  },
];
