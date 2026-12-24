import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
import { webhookReceiptCutoff } from "../src/backend/webhook-route-store";

const { webhookReceiptCutoffNative } = nativeAdapter("webhook-receipt-cutoff").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "webhook-receipt-cutoff-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly receivedAt: string;
}

const cases: Case[] = [
  { name: "plain", receivedAt: "2026-12-10T12:00:00.000Z" },
  { name: "month-boundary", receivedAt: "2026-03-01T00:00:00.000Z" },
  { name: "leap-february", receivedAt: "2024-02-29T23:59:59.999Z" },
  { name: "year-boundary", receivedAt: "2026-01-05T08:30:00.000Z" },
  { name: "offset-plus", receivedAt: "2026-12-10T14:00:00.000+02:00" },
  { name: "offset-minus", receivedAt: "2026-12-10T07:00:00.000-05:00" },
  { name: "no-millis", receivedAt: "2026-12-10T12:00:00Z" },
  { name: "date-only", receivedAt: "2026-12-10" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = webhookReceiptCutoff(entry.receivedAt);
  const native = webhookReceiptCutoffNative(entry.receivedAt);
  const wired = webhookReceiptCutoff(entry.receivedAt);
  const pass = wired === expected && native === expected;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

const invalidNative = webhookReceiptCutoffNative("not-a-date");
results.push({
  name: "invalid-abstains",
  pass: invalidNative === undefined,
  nativeUsed: invalidNative !== undefined,
});

const noZoneNative = webhookReceiptCutoffNative("2026-12-10T12:00:00");
results.push({
  name: "no-zone-abstains",
  pass: noZoneNative === undefined,
  nativeUsed: noZoneNative !== undefined,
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
  throw new Error(`${report.failed} webhook receipt cutoff case(s) differ. See ${join(outDir, "report.json")}`);
}
