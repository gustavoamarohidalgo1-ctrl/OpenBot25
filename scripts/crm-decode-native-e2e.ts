import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeLibrary } from "../src/backend/native-request";
import {
  decodeCrmActivity,
  decodeCrmCustomer,
  decodeCrmCustomerRecord,
  decodeCrmPayment,
  decodePlan,
  decodeSource,
  decodeStatus,
  decodeTag,
  publicPayment,
} from "../src/backend/crm/crm-store";

const { select } = nativeLibrary("crm/crm-decode");
const decoded = (op: string, row: DynamicRecord) => select("text", { op, row });

const outDir = join(import.meta.dir, "..", ".openbot-build", "crm-decode-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function check(name: string, native: string | undefined, expected: unknown): CaseResult {
  const parsedNative = native === undefined ? undefined : JSON.parse(native);
  return { name, pass: native !== undefined && same(parsedNative, expected), nativeUsed: native !== undefined };
}

const customerRow: DynamicRecord = {
  name: "Acme Inc",
  contact_name: "Ada Lovelace",
  contact_email: "ada@acme.example",
  phone: "+1 555 0100",
  billing_email: "billing@acme.example",
  domain: "acme.example",
  tax_id: "TAX-9",
  address: "1 Main St",
  stripe_customer_id: "cus_123",
  notes: "vip",
  customer_id: "cust-1",
  number: 7,
  status_id: "st-active",
  owner_agent_id: null,
  method: "stripe",
  currency: "USD",
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-02T00:00:00.000Z",
  revision: 3,
  source_id: "src-1",
  source_ref: "ref-9",
  source_kind: "stripe",
};

const planRow: DynamicRecord = {
  plan_id: "plan-1",
  customer_id: "cust-1",
  name: "Pro",
  amount_minor: 2900,
  every: "month",
  starts_on: "2026-02-01",
  ends_on: null,
  source_kind: null,
};

const paymentRow: DynamicRecord = {
  payment_id: "pay-1",
  number: 11,
  customer_id: "cust-1",
  plan_id: "plan-1",
  label: "Feb",
  amount_minor: 2900,
  currency: "USD",
  due_on: "2026-02-01",
  paid_at: null,
  method: "transfer",
  source_kind: "stripe",
  customer_number: 7,
  customer_name: "Acme Inc",
};

const activityRow: DynamicRecord = {
  activity_id: "act-1",
  customer_id: "cust-1",
  actor_kind: "person",
  actor_id: "user-1",
  actor_name: "Ada",
  kind: "note",
  details_json: '{"text":"hello","count":2,"flag":true,"nested":{"a":1}}',
  proposed_by: null,
  created_at: "2026-01-03T00:00:00.000Z",
};

const sourceRow: DynamicRecord = {
  source_id: "src-1",
  kind: "stripe",
  test_mode: 1,
  account_label: "Main",
  key_hint: "sk_live_...1234",
  state: "ok",
  error_code: null,
  synced_at: "2026-01-04T00:00:00.000Z",
  connected_at: "2025-12-01T00:00:00.000Z",
  skipped_json: '{"currency":2,"interval":0,"limit":"x"}',
};

const statusRow: DynamicRecord = {
  status_id: "st-active",
  label: "Active",
  tone: "success-light",
  position: 1,
};

const tagRow: DynamicRecord = { tag_id: "tag-1", label: "vip" };

const fullCustomerRow: DynamicRecord = {
  ...customerRow,
  tag_ids: '["tag-1","tag-2"]',
  plans: JSON.stringify([planRow]),
  paid_minor: 5800,
  open_minor: 2900,
  late_minor: 0,
  next_due_on: "2026-03-01",
  last_paid_at: null,
};

const results: CaseResult[] = [
  check("customer-record", decoded("decodeCustomerRecord", customerRow), decodeCrmCustomerRecord(customerRow)),
  check("plan", decoded("decodePlan", planRow), decodePlan(planRow)),
  check("payment", decoded("decodePayment", paymentRow), decodeCrmPayment(paymentRow)),
  check(
    "public-payment",
    decoded("publicPayment", { ...decodeCrmPayment(paymentRow) }),
    publicPayment(decodeCrmPayment(paymentRow)),
  ),
  check("activity", decoded("decodeActivity", activityRow), decodeCrmActivity(activityRow)),
  check("source", decoded("decodeSource", sourceRow), decodeSource(sourceRow)),
  check("status", decoded("decodeStatus", statusRow), decodeStatus(statusRow)),
  check("tag", decoded("decodeTag", tagRow), decodeTag(tagRow)),
  check("customer-full", decoded("decodeCustomer", fullCustomerRow), decodeCrmCustomer(fullCustomerRow)),
];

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
  throw new Error(`${report.failed} crm decode case(s) differ. See ${join(outDir, "report.json")}`);
}
