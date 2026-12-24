import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { BrowserCardField, BrowserCardFieldDescription } from "../src/backend/browser-card-fill";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import type { VaultCardSecret } from "../src/backend/vault-items";

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-card-fill-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => unknown, expected: unknown): void {
  let pass = true;
  try {
    assert.deepStrictEqual(run(), expected);
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

interface CardFieldFill {
  readonly description: BrowserCardFieldDescription | null;
  readonly accepts: boolean;
  readonly text: string | null;
}

const fill = (field: BrowserCardField, secret: VaultCardSecret, target: unknown): CardFieldFill =>
  snapshotReply<"snapshotCardField", CardFieldFill>("snapshotCardField", "cardFieldFill", {
    field,
    card: secret,
    description: target,
  });

function description(overrides: Partial<BrowserCardFieldDescription> = {}): BrowserCardFieldDescription {
  return {
    connected: true,
    secure: true,
    origin: "https://example.test",
    tag: "input",
    type: "text",
    multiple: false,
    disabled: false,
    maxLength: -1,
    placeholder: "MM/YY",
    sendsGet: false,
    network: false,
    ...overrides,
  };
}

const card: VaultCardSecret = {
  number: "4111 1111-1111 1111",
  securityCode: "123",
  expMonth: 3,
  expYear: 2031,
  nameOnCard: "  Ada Lovelace  ",
};

const validRecord: DynamicRecord = {
  connected: true,
  secure: true,
  origin: "https://example.test",
  tag: "input",
  type: "text",
  multiple: false,
  disabled: false,
  maxLength: 19,
  placeholder: "MM/YY",
  sendsGet: false,
  network: true,
};

check("kinds:valid-record", () => fill("number", card, validRecord).description, validRecord);
for (const field of ["connected", "origin", "maxLength", "placeholder"] as const) {
  const bad: DynamicRecord = { ...validRecord, [field]: field === "maxLength" ? "bad" : 42 };
  check(`kinds:bad-${field}`, () => fill("number", card, bad).description, null);
}
check("kinds:non-record", () => fill("number", card, "x").description, null);

interface AcceptCase {
  readonly name: string;
  readonly field: BrowserCardField;
  readonly tag: string;
  readonly type: string;
  readonly multiple: boolean;
  readonly expected: boolean;
}

const acceptCases: AcceptCase[] = [
  { name: "select-month", field: "expMonth", tag: "select", type: "", multiple: false, expected: true },
  { name: "select-year", field: "expYear", tag: "select", type: "", multiple: false, expected: true },
  { name: "select-number", field: "number", tag: "select", type: "", multiple: false, expected: false },
  { name: "select-multiple", field: "expMonth", tag: "select", type: "", multiple: true, expected: false },
  { name: "input-text", field: "number", tag: "input", type: "text", multiple: false, expected: true },
  { name: "input-password", field: "securityCode", tag: "input", type: "password", multiple: false, expected: true },
  { name: "input-checkbox", field: "number", tag: "input", type: "checkbox", multiple: false, expected: false },
  { name: "other-tag", field: "number", tag: "textarea", type: "text", multiple: false, expected: false },
];

for (const entry of acceptCases) {
  check(
    `accept:${entry.name}`,
    () => fill(entry.field, card, description({ tag: entry.tag, type: entry.type, multiple: entry.multiple })).accepts,
    entry.expected,
  );
}

const textFor = (field: BrowserCardField, target: BrowserCardFieldDescription) => fill(field, card, target).text;

check("text:number-digits", () => textFor("number", description()), "4111111111111111");
check("text:security-code", () => textFor("securityCode", description()), "123");
check("text:name-trimmed", () => textFor("nameOnCard", description()), "Ada Lovelace");
check("text:month-padded", () => textFor("expMonth", description()), "03");
check("text:year-full", () => textFor("expYear", description({ maxLength: -1 })), "2031");
check("text:year-short-by-length", () => textFor("expYear", description({ maxLength: 2 })), "31");
check("text:year-short-by-placeholder", () => textFor("expYear", description({ placeholder: "YY" })), "31");
check("text:expiry-default", () => textFor("expiry", description()), "03/31");
check("text:expiry-max4", () => textFor("expiry", description({ maxLength: 4, placeholder: "" })), "0331");
check("text:expiry-max6", () => textFor("expiry", description({ maxLength: 6, placeholder: "" })), "032031");
check("text:expiry-max7", () => textFor("expiry", description({ maxLength: 7, placeholder: "" })), "03/2031");
check("text:expiry-letter-short", () => textFor("expiry", description({ placeholder: "MM/YY" })), "03/31");
check("text:expiry-letter-full", () => textFor("expiry", description({ placeholder: "MM/YYYY" })), "03/2031");
check("text:expiry-digit-short", () => textFor("expiry", description({ placeholder: "12/34" })), "03/31");
check("text:expiry-digit-full", () => textFor("expiry", description({ placeholder: "12/2034" })), "03/2031");

{
  const emptyCard: VaultCardSecret = {
    number: "no digits",
    securityCode: "",
    expMonth: 3,
    expYear: 2031,
    nameOnCard: "   ",
  };
  check("text:empty-number-null", () => fill("number", emptyCard, description()).text, null);
  check("text:empty-code-null", () => fill("securityCode", emptyCard, description()).text, null);
  check("text:blank-name-null", () => fill("nameOnCard", emptyCard, description()).text, null);
}

check(
  "text:nonascii",
  () => fill("nameOnCard", { ...card, nameOnCard: "Café Owner" }, description()).text,
  "Café Owner",
);

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) throw new Error(`${report.failed} browser-card-fill case(s) differ. See ${join(outDir, "report.json")}`);
