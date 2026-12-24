import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationNearPayment } from "@openbot/contracts/ipc";
import { nearPaymentText } from "../src/backend/agent/near-payment-message";
import { nativeAdapter } from "../src/backend/native-request";

const { nearPaymentKeyNative } = nativeAdapter("agent/near-payment-message").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "near-payment-message-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly state: ConversationNearPayment["state"];
  readonly key: string;
}

function payment(state: ConversationNearPayment["state"]): ConversationNearPayment {
  return {
    domain: "alice.near",
    amount: "1.5",
    symbol: "NEAR",
    reason: "test payment",
    state,
    automatic: false,
    transactionHash: null,
    detail: null,
  };
}

const cases: Case[] = [
  { name: "sending", state: "sending", key: "sending" },
  { name: "paid", state: "paid", key: "paid" },
  { name: "uncertain", state: "uncertain", key: "uncertain" },
  { name: "rejected", state: "rejected", key: "notPaid" },
  { name: "failed", state: "failed", key: "notPaid" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  process.env.OPENBOT_NEAR_PAYMENT_MESSAGE_DISABLED = "1";
  const expectedText = nearPaymentText(payment(entry.state));
  delete process.env.OPENBOT_NEAR_PAYMENT_MESSAGE_DISABLED;
  const native = nearPaymentKeyNative(entry.state);
  const wiredText = nearPaymentText(payment(entry.state));
  process.env.OPENBOT_NEAR_PAYMENT_MESSAGE_DISABLED = "1";
  const fallbackText = nearPaymentText(payment(entry.state));
  delete process.env.OPENBOT_NEAR_PAYMENT_MESSAGE_DISABLED;
  const pass = wiredText === expectedText && fallbackText === expectedText && native === entry.key;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}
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
  throw new Error(`${report.failed} near payment message case(s) differ. See ${join(outDir, "report.json")}`);
}
