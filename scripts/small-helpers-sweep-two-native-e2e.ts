import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sourceText } from "@openbot/i18n/source";

import { operations as crmStoreOps } from "../src/backend/crm/crm-store-native";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const { refusalTextNative } = nativeAdapter("dashboard-store").required;
const { decodeDirectCursorNative } = nativeInlineAdapter("team-chat-store", "openbot_native_team_chat_store_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "small-helpers-sweep-two-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "dashboard-refusal",
  refusalTextNative("card-limit", {
    cardLimit: "LIMIT",
    cardGone: "GONE",
    cardSize: "SIZE",
    chart: "CHART",
    content: "CONTENT",
    refresh: "REFRESH",
  }),
  "LIMIT",
);
push(
  results,
  "dashboard-refusal-taken",
  refusalTextNative("taken-id", {
    cardLimit: "LIMIT",
    cardGone: "GONE",
    cardSize: "SIZE",
    chart: "CHART",
    content: "CONTENT",
    refresh: "REFRESH",
  }),
  "CONTENT",
);
push(
  results,
  "dashboard-refusal-real",
  refusalTextNative("unknown-card", {
    cardLimit: sourceText("error.backend.dashboardCardLimit", { limit: 3 }),
    cardGone: sourceText("error.backend.dashboardCardGone"),
    cardSize: sourceText("error.backend.dashboardCardSize"),
    chart: sourceText("error.backend.dashboardChart"),
    content: sourceText("error.backend.dashboardContent"),
    refresh: sourceText("error.backend.dashboardRefresh"),
  }),
  sourceText("error.backend.dashboardCardGone"),
);

push(
  results,
  "customer-text",
  crmStoreOps.customerTextNative({
    name: "Acme",
    contact_name: "Ada",
    contact_email: "ada@example.com",
    phone: "555",
    billing_email: "bill@example.com",
    domain: "acme.example",
    tax_id: "T-1",
    address: "1 Main St",
    stripe_customer_id: "cus_1",
    notes: "hi",
  }),
  {
    name: "Acme",
    contactName: "Ada",
    contactEmail: "ada@example.com",
    phone: "555",
    billingEmail: "bill@example.com",
    domain: "acme.example",
    taxId: "T-1",
    address: "1 Main St",
    stripeCustomerId: "cus_1",
    notes: "hi",
  },
);

const cursor = Buffer.from(JSON.stringify({ version: 1, sequence: 42 }), "utf8").toString("base64url");
push(results, "direct-cursor", decodeDirectCursorNative(cursor), { sequence: 42 });
const badCursor = Buffer.from(JSON.stringify({ version: 2, sequence: 42 }), "utf8").toString("base64url");
push(results, "direct-cursor-bad", decodeDirectCursorNative(badCursor), {
  error: "The direct-message page cursor is invalid.",
});
push(results, "direct-cursor-junk", decodeDirectCursorNative("!!!not-json!!!"), {
  error: "The direct-message page cursor is invalid.",
});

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
  throw new Error(`${report.failed} small helper two case(s) differ. See ${join(outDir, "report.json")}`);
}
