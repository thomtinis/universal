import { choice, number, readNumber, table, type FormTool } from "./tool.ts";

const category = "Everyday utilities";

const quantities: Record<string, Record<string, number>> = {
  Length: {
    Kilometres: 1000,
    Metres: 1,
    Centimetres: 0.01,
    Millimetres: 0.001,
    Miles: 1609.344,
    Yards: 0.9144,
    Feet: 0.3048,
    Inches: 0.0254,
    "Nautical miles": 1852,
  },
  Weight: {
    Tonnes: 1000,
    Kilograms: 1,
    Grams: 0.001,
    Milligrams: 0.000001,
    Pounds: 0.45359237,
    Ounces: 0.028349523125,
    Stone: 6.35029318,
  },
  Volume: {
    "Cubic metres": 1000,
    Litres: 1,
    Millilitres: 0.001,
    "US gallons": 3.785411784,
    "US cups": 0.2365882365,
    "US fluid ounces": 0.0295735295625,
    "Imperial gallons": 4.54609,
    "Imperial pints": 0.56826125,
  },
  Area: {
    "Square kilometres": 1_000_000,
    Hectares: 10_000,
    "Square metres": 1,
    "Square centimetres": 0.0001,
    "Square miles": 2589988.110336,
    Acres: 4046.8564224,
    "Square feet": 0.09290304,
  },
  Speed: {
    "Kilometres per hour": 1 / 3.6,
    "Metres per second": 1,
    "Miles per hour": 0.44704,
    Knots: 1852 / 3600,
    "Feet per second": 0.3048,
  },
  Pressure: { Bar: 100_000, Pascals: 1, Kilopascals: 1000, Atmospheres: 101_325, "Pounds per square inch": 6894.757293168 },
  Energy: {
    "Kilowatt hours": 3_600_000,
    Joules: 1,
    Kilojoules: 1000,
    Kilocalories: 4184,
    "British thermal units": 1055.05585262,
  },
};

const show = (value: number) => String(Number(value.toPrecision(10)));

export const convertAll = (quantity: string, unit: string, amount: number) =>
  Object.entries(quantities[quantity]).map(
    ([name, factor]) => [name, show((amount * quantities[quantity][unit]) / factor)] as const,
  );

const linearTools = Object.entries(quantities).map(
  ([quantity, units]): FormTool => ({
    id: quantity.toLowerCase(),
    name: `${quantity} converter`,
    description: `Convert ${Object.keys(units).slice(0, 4).join(", ").toLowerCase()} and more.`,
    category,
    keywords: "unit " + Object.keys(units).join(" "),
    fields: [number("amount", "Amount", "1"), choice("unit", "Unit", Object.keys(units))],
    run: ({ amount, unit }) => table(convertAll(quantity, unit, readNumber(amount, "Amount"))),
  }),
);

function temperature({ amount, unit }: Record<string, string>) {
  const value = readNumber(amount, "Amount");
  const celsius = unit === "Celsius" ? value : unit === "Fahrenheit" ? ((value - 32) * 5) / 9 : value - 273.15;
  if (celsius < -273.15) throw new Error("This is below absolute zero.");
  return table([
    ["Celsius", show(celsius)],
    ["Fahrenheit", show((celsius * 9) / 5 + 32)],
    ["Kelvin", show(celsius + 273.15)],
  ]);
}

const sizes: Record<string, number> = {
  Bytes: 1,
  KB: 1e3,
  MB: 1e6,
  GB: 1e9,
  TB: 1e12,
  KiB: 2 ** 10,
  MiB: 2 ** 20,
  GiB: 2 ** 30,
  TiB: 2 ** 40,
};

function transfer({ amount, unit, speed }: Record<string, string>) {
  const bytes = readNumber(amount, "Size", 0) * sizes[unit];
  const seconds = (bytes * 8) / (readNumber(speed, "Speed", 0.001) * 1e6);
  const whole = Math.ceil(seconds);
  const time = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, whole % 60];
  return table([
    ...Object.entries(sizes).map(([name, factor]) => [name, show(bytes / factor)] as const),
    ["Transfer time", `${time[0]} h ${time[1]} min ${time[2]} s`],
  ]);
}

export const unitTools: FormTool[] = [
  ...linearTools,
  {
    id: "temperature",
    name: "Temperature converter",
    description: "Convert Celsius, Fahrenheit and Kelvin.",
    category,
    keywords: "unit",
    fields: [number("amount", "Amount", "20"), choice("unit", "Unit", ["Celsius", "Fahrenheit", "Kelvin"])],
    run: temperature,
  },
  {
    id: "data-size",
    name: "Data size and transfer time",
    description: "Convert file sizes and estimate how long a transfer takes.",
    category,
    keywords: "download megabyte gigabyte unit",
    note: "1 MB is 1000 KB, 1 MiB is 1024 KiB. Real transfers are slower than the line speed.",
    fields: [
      number("amount", "Size", "1"),
      choice("unit", "Unit", Object.keys(sizes), "GB"),
      number("speed", "Speed in megabits per second", "100"),
    ],
    run: transfer,
  },
];
