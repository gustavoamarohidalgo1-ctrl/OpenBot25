import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const callNative1 = nativeAdapter("messaging/slack/slack-events");
const operations = callNative1.api;

const slackEventsOps = operations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "parse-route-record-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | null | undefined): object | string | null | undefined {
  return text === undefined || text === null ? text : JSON.parse(text);
}
const results: CaseResult[] = [];
const record = parseNative(slackEventsOps.parseRouteRecordNative('{"type":"event_callback","n":1}'));
results.push({
  name: "record-ok",
  pass: isDynamicRecord(record) && record.type === "event_callback" && record.n === 1,
  nativeUsed: record !== undefined && record !== null,
});
const bad = slackEventsOps.parseRouteRecordNative("{not json");
results.push({
  name: "record-bad",
  pass: bad === null,
  nativeUsed: bad !== undefined,
});
const list = slackEventsOps.parseRouteRecordNative("[1,2]");
results.push({
  name: "record-list",
  pass: list === null,
  nativeUsed: list !== undefined,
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
  throw new Error(`${report.failed} parse route record case(s) differ. See ${join(outDir, "report.json")}`);
}
