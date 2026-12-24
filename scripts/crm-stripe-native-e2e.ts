import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { crmDocument } from "../src/backend/crm/crm-decode-native";
import { nativeLibrary } from "../src/backend/native-request";

const { select } = nativeLibrary("crm/crm-stripe");
const stripePlan = (fields: object) =>
  crmDocument("crmStripePlan", select("text", { op: "stripePlan", ...fields }));
const stripePayment = (fields: object) =>
  crmDocument("crmStripePayment", select("text", { op: "stripePayment", ...fields }));

const outDir = join(import.meta.dir, "..", ".openbot-build", "crm-stripe-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const plan = stripePlan({
  subscription: {
    id: "sub_1",
    currency: "usd",
    start_date: 1767225600,
    items: {
      data: [
        {
          quantity: 2,
          price: {
            unit_amount: 500,
            nickname: "Pro",
            recurring: { interval: "month", interval_count: 1, usage_type: "licensed" },
          },
        },
        {
          quantity: 1,
          price: { unit_amount: 9999, recurring: { interval: "month", interval_count: 1, usage_type: "metered" } },
        },
      ],
    },
  },
  customer: { id: "cus_1", name: "Acme", email: "a@example.com", currency: null },
  currency: "USD",
  names: ["Pro"],
  startsOn: "2026-01-01",
  endsOn: null,
  amountMinorLimit: 100000000,
  hundredthsOnly: ["ISK", "UGX"],
  fallbackCurrency: "EUR",
});
results.push({
  name: "stripe-plan",
  pass:
    plan !== undefined &&
    plan.amountMinor === 1000 &&
    plan.name === "Pro" &&
    plan.every === "month" &&
    plan.customer.currency === "USD",
  nativeUsed: plan !== undefined,
});
const payment = stripePayment({
  invoice: {
    id: "in_1",
    status: "paid",
    amount_due: 1200,
    amount_paid: 1200,
    currency: "eur",
    number: "INV-1",
    parent: { subscription_details: { subscription: "sub_9" } },
  },
  customer: { id: "cus_1", name: "Acme" },
  dueOn: "2026-01-15",
  paidAt: "2026-01-10T00:00:00.000Z",
  amountMinorLimit: 100000000,
  hundredthsOnly: ["ISK", "UGX"],
  fallbackCurrency: "EUR",
});
results.push({
  name: "stripe-payment",
  pass:
    payment !== undefined &&
    payment.amountMinor === 1200 &&
    payment.planRef === "stripe:sub_9" &&
    payment.label === "INV-1" &&
    payment.removed === false &&
    isDynamicRecord(payment.customer),
  nativeUsed: payment !== undefined,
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
  throw new Error(`${report.failed} crm stripe case(s) differ. See ${join(outDir, "report.json")}`);
}
