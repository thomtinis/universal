import { Decimal } from "decimal.js";
import { choice, number, readNumber, readWhole, table, type FormTool } from "./tool.ts";

const category = "Everyday utilities";
const estimate = "This is an estimate, not financial advice.";
const LIMIT = 1e12;

Decimal.set({ precision: 40, rounding: Decimal.ROUND_HALF_UP });

function amount(value: string, label: string, min = 0) {
  readNumber(value, label, min, LIMIT);
  return new Decimal(value.trim());
}

function positive(value: string, label: string) {
  const result = amount(value, label);
  if (result.isZero()) throw new Error(`${label} must be more than 0.`);
  return result;
}

const money = (value: Decimal) => value.toFixed(2);
const percent = (value: Decimal) => `${value.toDecimalPlaces(2)} %`;
const monthlyRate = (value: string) => amount(value, "Yearly interest rate").div(1200);

export function loan(principal: Decimal, rate: Decimal, months: number) {
  const exact = rate.isZero()
    ? principal.div(months)
    : principal.times(rate).div(new Decimal(1).minus(rate.plus(1).pow(-months)));
  const payment = exact.toDecimalPlaces(2);
  let balance = principal.toDecimalPlaces(2);
  const schedule = [];
  for (let month = 1; month <= months; month++) {
    const interest = balance.times(rate).toDecimalPlaces(2);
    const owed = balance.plus(interest);
    const paid = month === months ? owed : Decimal.min(payment, owed);
    balance = owed.minus(paid);
    schedule.push({ month, paid, interest, balance });
  }
  return { payment, schedule };
}

function describeLoan(values: Record<string, string>) {
  const principal = positive(values.principal, "Loan amount");
  const { payment, schedule } = loan(principal, monthlyRate(values.rate), readWhole(values.months, "Months", 1, 1200));
  const interest = Decimal.sum(...schedule.map((row) => row.interest));
  const header = ["Month", "Payment", "Interest", "Remaining"];
  const rows = schedule.map((row) => [String(row.month), money(row.paid), money(row.interest), money(row.balance)]);
  return [
    table([
      ["Monthly payment", money(payment)],
      ["Total interest", money(interest)],
      ["Total paid", money(principal.plus(interest))],
    ]),
    "",
    ...[header, ...rows].map((row) => row.map((cell) => cell.padStart(14)).join("")),
  ].join("\n");
}

function growth(rate: Decimal, months: number) {
  const factor = rate.plus(1).pow(months);
  return { factor, deposits: rate.isZero() ? new Decimal(months) : factor.minus(1).div(rate) };
}

function compound(values: Record<string, string>) {
  const start = amount(values.start, "Starting amount");
  const monthly = amount(values.monthly, "Monthly deposit");
  const months = readWhole(values.years, "Years", 1, 100) * 12;
  const { factor, deposits } = growth(monthlyRate(values.rate), months);
  const final = start.times(factor).plus(monthly.times(deposits));
  const paidIn = start.plus(monthly.times(months));
  return table([
    ["Final amount", money(final)],
    ["Paid in", money(paidIn)],
    ["Interest earned", money(final.minus(paidIn))],
  ]);
}

function savingsGoal(values: Record<string, string>) {
  const goal = positive(values.goal, "Goal");
  const months = readWhole(values.months, "Months", 1, 1200);
  const { factor, deposits } = growth(monthlyRate(values.rate), months);
  const missing = goal.minus(amount(values.current, "Already saved").times(factor));
  const monthly = Decimal.max(0, missing.div(deposits)).toDecimalPlaces(2, Decimal.ROUND_UP);
  return table([["Save each month", money(monthly)]]);
}

function vat({ price, rate, direction }: Record<string, string>) {
  const value = amount(price, "Price");
  const factor = amount(rate, "VAT rate").div(100).plus(1);
  const net = (direction === "Add VAT" ? value : value.div(factor)).toDecimalPlaces(2);
  const gross = (direction === "Add VAT" ? value.times(factor) : value).toDecimalPlaces(2);
  return table([
    ["Without VAT", money(net)],
    ["VAT", money(gross.minus(net))],
    ["With VAT", money(gross)],
  ]);
}

function margin(values: Record<string, string>) {
  const [cost, price] = [positive(values.cost, "Cost"), positive(values.price, "Selling price")];
  const profit = price.minus(cost);
  return table([
    ["Profit", money(profit)],
    ["Margin", percent(profit.div(price).times(100))],
    ["Markup", percent(profit.div(cost).times(100))],
  ]);
}

export function splitBill(total: Decimal, people: number) {
  const cents = total.times(100).toDecimalPlaces(0);
  const share = cents.divToInt(people);
  const extra = cents.minus(share.times(people)).toNumber();
  return { share: share.div(100), higherShare: share.plus(1).div(100), extra };
}

function describeSplit(values: Record<string, string>) {
  const total = amount(values.total, "Bill").times(amount(values.tip, "Tip").div(100).plus(1)).toDecimalPlaces(2);
  const people = readWhole(values.people, "People", 1, 1000);
  const { share, higherShare, extra } = splitBill(total, people);
  const rows: [string, string][] = [["Total with tip", money(total)]];
  if (extra) rows.push([`${extra} of ${people} people pay`, money(higherShare)]);
  rows.push([extra ? `${people - extra} of ${people} people pay` : "Each person pays", money(share)]);
  return table(rows);
}

function trip(values: Record<string, string>) {
  const fuel = amount(values.distance, "Distance").times(amount(values.consumption, "Consumption")).div(100);
  const cost = fuel.times(amount(values.price, "Fuel price"));
  return table([
    ["Fuel needed", `${fuel.toDecimalPlaces(2)} litres`],
    ["Trip cost", money(cost)],
    ["Cost per person", money(cost.div(readWhole(values.people, "People", 1, 1000)))],
  ]);
}

function percentages({ first, second }: Record<string, string>) {
  const [a, b] = [amount(first, "First number", -LIMIT), amount(second, "Second number", -LIMIT)];
  const short = (value: Decimal) => value.toDecimalPlaces(6).toString();
  return table([
    [`${a} % of ${b}`, short(a.times(b).div(100))],
    [`${a} as a share of ${b}`, b.isZero() ? "not defined" : `${short(a.div(b).times(100))} %`],
    [`Change from ${a} to ${b}`, a.isZero() ? "not defined" : `${short(b.minus(a).div(a.abs()).times(100))} %`],
  ]);
}

export const moneyTools: FormTool[] = [
  {
    id: "percentage",
    name: "Percentage calculator",
    description: "Work out shares, percentages and changes.",
    category,
    fields: [number("first", "First number", "20"), number("second", "Second number", "150")],
    run: percentages,
  },
  {
    id: "loan",
    name: "Loan calculator",
    description: "Find the monthly payment and the full repayment schedule.",
    category,
    keywords: "mortgage credit interest",
    note: `Payment = amount × r ÷ (1 − (1 + r)^−months), where r is the yearly rate ÷ 12. Each month is rounded to cents, and the last payment settles the rest. ${estimate}`,
    fields: [
      number("principal", "Loan amount", "10000"),
      number("rate", "Yearly interest rate in %", "5"),
      number("months", "Months", "24"),
    ],
    run: describeLoan,
  },
  {
    id: "compound-interest",
    name: "Compound interest calculator",
    description: "See how savings grow with interest and monthly deposits.",
    category,
    note: `Interest is added every month at the yearly rate ÷ 12. Deposits are made at the end of each month. Taxes and fees are not included. ${estimate}`,
    fields: [
      number("start", "Starting amount", "1000"),
      number("monthly", "Monthly deposit", "100"),
      number("rate", "Yearly interest rate in %", "4"),
      number("years", "Years", "10"),
    ],
    run: compound,
  },
  {
    id: "savings-goal",
    name: "Savings goal calculator",
    description: "Find out how much to save each month.",
    category,
    note: `Deposit = (goal − saved × (1 + r)^months) ÷ (((1 + r)^months − 1) ÷ r), where r is the yearly rate ÷ 12. Deposits are made at the end of each month. ${estimate}`,
    fields: [
      number("goal", "Goal", "5000"),
      number("current", "Already saved", "500"),
      number("rate", "Yearly interest rate in %", "2"),
      number("months", "Months", "24"),
    ],
    run: savingsGoal,
  },
  {
    id: "vat",
    name: "VAT calculator",
    description: "Add VAT to a price or take it out.",
    category,
    keywords: "tax sales",
    note: `With VAT = without VAT × (1 + rate ÷ 100). Check which rate applies to you. ${estimate}`,
    fields: [
      number("price", "Price", "100"),
      number("rate", "VAT rate in %", "20"),
      choice("direction", "Direction", ["Add VAT", "Remove VAT"]),
    ],
    run: vat,
  },
  {
    id: "margin",
    name: "Profit margin and markup calculator",
    description: "Compare cost and selling price.",
    category,
    note: `Margin = profit ÷ selling price. Markup = profit ÷ cost. ${estimate}`,
    fields: [number("cost", "Cost", "60"), number("price", "Selling price", "100")],
    run: margin,
  },
  {
    id: "bill-split",
    name: "Bill splitter",
    description: "Share a bill and tip fairly, down to the last cent.",
    category,
    keywords: "tip restaurant",
    note: `Total = bill × (1 + tip ÷ 100). Left-over cents are shared out one by one. ${estimate}`,
    fields: [number("total", "Bill", "100"), number("tip", "Tip in %", "10"), number("people", "People", "3")],
    run: describeSplit,
  },
  {
    id: "currency",
    name: "Currency calculator",
    description: "Convert money with an exchange rate you enter.",
    category,
    note: `Result = amount × rate. The app does not look up rates, and fees are not included. ${estimate}`,
    fields: [number("value", "Amount", "100"), number("rate", "1 unit equals", "1.1")],
    run: ({ value, rate }) => {
      const [base, factor] = [amount(value, "Amount"), positive(rate, "Exchange rate")];
      return table([
        ["Converted", money(base.times(factor))],
        ["The other way round", money(base.div(factor))],
      ]);
    },
  },
  {
    id: "trip-cost",
    name: "Fuel and trip cost calculator",
    description: "Estimate the fuel and cost of a drive.",
    category,
    keywords: "car petrol gas",
    note: `Fuel = distance × consumption ÷ 100. Cost = fuel × price. ${estimate}`,
    fields: [
      number("distance", "Distance in km", "300"),
      number("consumption", "Litres per 100 km", "6.5"),
      number("price", "Fuel price per litre", "1.75"),
      number("people", "People", "1"),
    ],
    run: trip,
  },
];
