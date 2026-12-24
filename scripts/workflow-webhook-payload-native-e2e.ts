import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { EXTERNAL_EVENT_END, EXTERNAL_EVENT_START } from "../src/backend/webhook-trigger";
import { workflowWebhookPayloadNative } from "../src/backend/workflows/workflow-schedule-output-native";
import { workflowWebhookPayload } from "../src/backend/workflows/workflow-triggers";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-webhook-payload-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const EXTERNAL_START = EXTERNAL_EVENT_START;
const EXTERNAL_END = EXTERNAL_EVENT_END;
const event = {
  deliveryId: "d1",
  eventType: "issue.opened",
  occurredAt: "2026-01-01T00:00:00Z",
  receivedAt: "2026-01-01T00:01:00Z",
  data: { action: "opened", count: 3, nested: { ok: true } },
};
const results: CaseResult[] = [];
for (const { name, data } of [
  { name: "webhook-payload", data: event.data },
  { name: "webhook-payload-long", data: { text: "año 日本 \\ ".repeat(12_000) } },
]) {
  const received = { ...event, data };
  const native = workflowWebhookPayloadNative("node-1", received, event.receivedAt, EXTERNAL_START, EXTERNAL_END);
  const wired = workflowWebhookPayload("node-1", received);
  const pass =
    wired === native &&
    native.includes(JSON.stringify(data)) &&
    native.includes('"version":1') &&
    native.includes('"triggerId":"node-1"');
  results.push({ name, pass, nativeUsed: true });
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
  throw new Error(`${report.failed} workflow webhook payload case(s) differ. See ${join(outDir, "report.json")}`);
}
