import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { CRM_PRIVATE_FIELDS, type CrmPrivateField } from "@openbot/contracts/ipc";
import { isScalar } from "../src/backend/native-guards";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("crm/crm-agent-view", "openbot_native_crm_agent_view_v1");
const { crmFormatAmountNative, crmParseAmountNative } = callNative.api;
const crmHiddenListNative = (hidden: readonly CrmPrivateField[]) =>
  callNative.decode("crmHiddenListNative", { op: "hiddenList", fields: CRM_PRIVATE_FIELDS, hidden });
const crmCompactNative = (record: object) => callNative.select("record", { op: "compact", record }, "record");
const crmLimitNative = (limit: number | undefined) =>
  callNative.select("finite", { op: "limit", limit: limit ?? null });

function crmActivityPartsNative(kind: string, field: unknown): CrmPrivateField[] | undefined {
  if (typeof kind !== "string") return undefined;
  if (field !== undefined && !isScalar(field)) return undefined;
  return callNative.decode("crmActivityPartsNative", { op: "activityParts", kind, field: field ?? null });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "crm-agent-view-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const partCases: Array<{ kind: string; field: unknown; expected: string[] }> = [
  { kind: "status-changed", field: "name", expected: ["status"] },
  { kind: "tags-changed", field: null, expected: ["tags"] },
  { kind: "plan-created", field: "amountMinor", expected: ["plans", "amounts"] },
  { kind: "other", field: "ownerAgentId", expected: ["owner"] },
  { kind: "other", field: "method", expected: ["method"] },
  { kind: "other", field: "dueOn", expected: ["dates"] },
  { kind: "other", field: "paidAt", expected: ["dates"] },
  { kind: "other", field: "name", expected: [] },
  { kind: "plan-ended", field: "dueOn", expected: ["plans", "dates"] },
];

for (const entry of partCases) {
  const native = crmActivityPartsNative(entry.kind, entry.field);
  record(`parts:${entry.kind}:${String(entry.field)}`, same(native, entry.expected), native !== undefined);
}

const hiddenNative = crmHiddenListNative(["dates", "amounts", "name"]);
record(
  "hidden:list-order",
  same(
    hiddenNative,
    CRM_PRIVATE_FIELDS.filter((field) => ["dates", "amounts", "name"].includes(field)),
  ),
  hiddenNative !== undefined,
);
const hiddenEmpty = crmHiddenListNative([]);
record("hidden:empty", same(hiddenEmpty, []), hiddenEmpty !== undefined);

const formatCases: Array<{ minor: number; currency: string; exponent: number; expected: string }> = [
  { minor: 1200, currency: "USD", exponent: 2, expected: "12.00 USD" },
  { minor: 5, currency: "USD", exponent: 2, expected: "0.05 USD" },
  { minor: 0, currency: "USD", exponent: 2, expected: "0.00 USD" },
  { minor: 1000, currency: "JPY", exponent: 0, expected: "1000 JPY" },
  { minor: 12345, currency: "KWD", exponent: 3, expected: "12.345 KWD" },
  { minor: -505, currency: "USD", exponent: 2, expected: "-5.05 USD" },
  { minor: 50, currency: "USD", exponent: 2, expected: "0.50 USD" },
];

for (const entry of formatCases) {
  const native = crmFormatAmountNative(entry.minor, entry.currency, entry.exponent);
  record(`format:${entry.minor}:${entry.currency}`, native === entry.expected, native !== undefined);
}

type ParseExpected = { kind: "ok"; value: number } | { kind: "invalid" } | { kind: "decimals" };

const parseCases: Array<{
  text: string;
  currency: string;
  exponent: number;
  expected: ParseExpected;
}> = [
  { text: "12.00", currency: "USD", exponent: 2, expected: { kind: "ok", value: 1200 } },
  { text: "12", currency: "USD", exponent: 2, expected: { kind: "ok", value: 1200 } },
  { text: "12.5", currency: "USD", exponent: 2, expected: { kind: "ok", value: 1250 } },
  { text: "0.05", currency: "USD", exponent: 2, expected: { kind: "ok", value: 5 } },
  { text: "1,234.56", currency: "USD", exponent: 2, expected: { kind: "ok", value: 123456 } },
  { text: "1,234", currency: "USD", exponent: 2, expected: { kind: "ok", value: 123400 } },
  { text: "1,234,567.89", currency: "USD", exponent: 2, expected: { kind: "ok", value: 123456789 } },
  { text: "1234,567", currency: "USD", exponent: 2, expected: { kind: "invalid" } },
  { text: "12 USD", currency: "USD", exponent: 2, expected: { kind: "ok", value: 1200 } },
  { text: "12 eur", currency: "USD", exponent: 2, expected: { kind: "invalid" } },
  { text: "12.345", currency: "USD", exponent: 2, expected: { kind: "decimals" } },
  { text: "12.340", currency: "USD", exponent: 2, expected: { kind: "ok", value: 1234 } },
  { text: "", currency: "USD", exponent: 2, expected: { kind: "invalid" } },
  { text: "abc", currency: "USD", exponent: 2, expected: { kind: "invalid" } },
  { text: "12.", currency: "USD", exponent: 2, expected: { kind: "invalid" } },
  { text: ".5", currency: "USD", exponent: 2, expected: { kind: "invalid" } },
  { text: "9999999999999", currency: "USD", exponent: 2, expected: { kind: "invalid" } },
  { text: "99999999999", currency: "USD", exponent: 2, expected: { kind: "ok", value: 9999999999900 } },
  { text: "007.50", currency: "USD", exponent: 2, expected: { kind: "ok", value: 750 } },
  { text: "1000", currency: "JPY", exponent: 0, expected: { kind: "ok", value: 1000 } },
  { text: "1000.0", currency: "JPY", exponent: 0, expected: { kind: "ok", value: 1000 } },
  { text: "1000.5", currency: "JPY", exponent: 0, expected: { kind: "decimals" } },
  { text: " 12.00 ", currency: "USD", exponent: 2, expected: { kind: "ok", value: 1200 } },
  { text: "12.00 USD", currency: "USD", exponent: 2, expected: { kind: "ok", value: 1200 } },
];

for (const entry of parseCases) {
  const native = crmParseAmountNative(entry.text, entry.currency, entry.exponent);
  record(`parse:${JSON.stringify(entry.text)}`, same(native, entry.expected), native !== undefined);
}

const compactNative = crmCompactNative({
  a: 1,
  b: null,
  c: "",
  d: [],
  e: 0,
  f: false,
  g: [1],
  h: { x: 1 },
  i: "text",
  j: undefined,
});
record(
  "compact:mixed",
  same(compactNative, { a: 1, e: 0, f: false, g: [1], h: { x: 1 }, i: "text" }),
  compactNative !== undefined,
);

const limitCases: Array<{ limit: number | undefined; expected: number }> = [
  { limit: undefined, expected: 20 },
  { limit: 0, expected: 1 },
  { limit: -5, expected: 1 },
  { limit: 5.9, expected: 5 },
  { limit: 250, expected: 100 },
  { limit: 100, expected: 100 },
  { limit: 1, expected: 1 },
];

for (const entry of limitCases) {
  const native = crmLimitNative(entry.limit);
  record(`limit:${String(entry.limit)}`, native === entry.expected, native !== undefined);
}

const nonascii = crmFormatAmountNative(1200, "USÐ", 2);
record("format:nonascii", nonascii === "12.00 USÐ", true);
record("parse:nbsp-currency", same(crmParseAmountNative("1200.50\u00a0USD", "USD", 2), { kind: "ok", value: 120050 }), true);
record("compact:spanish", same(crmCompactNative({ nombre: "Año “nuevo” 😀" }), { nombre: "Año “nuevo” 😀" }), true);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} crm agent view case(s) differ. See ${join(outDir, "report.json")}`);
}
