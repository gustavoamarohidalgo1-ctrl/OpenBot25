import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const handoff = nativeInlineAdapter("agent/handoff-history", "openbot_native_handoff_history_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "handoff-render-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const fields = {
  header: "HEADER",
  handoffEnd: "END",
  hasOlder: false,
  stepsChars: 2000,
  recentChars: 24000,
  olderChars: 4000,
  handoffChars: 32000,
  headerChars: 2000,
  recentRows: [{ id: "m1", capturedText: "[messageId: m1]\nstep done", rendered: "hello from recent" }],
  latestRows: [{ id: "m2", rendered: "latest text" }],
  orderedIds: ["m1", "m2"],
};
const results: CaseResult[] = [];
const native = handoff.select("text", { op: "renderHandoff", ...fields });
results.push({
  name: "render-packet",
  pass:
    native ===
    "HEADER\n\nhello from recent\n\nlatest text\n\n--- older excerpts ---\n\n--- captured work steps ---\n\n[messageId: m1]\nstep done\n\nEND",
  nativeUsed: native !== undefined,
});
const overBudget = handoff.select("text", { op: "renderHandoff", ...fields, handoffChars: 10 });
results.push({
  name: "render-budget",
  pass: overBudget === "\u0001budget",
  nativeUsed: overBudget !== undefined,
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
  throw new Error(`${report.failed} handoff render case(s) differ. See ${join(outDir, "report.json")}`);
}
