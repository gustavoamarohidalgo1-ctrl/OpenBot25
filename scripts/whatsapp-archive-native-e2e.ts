import { nativeLibrary } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const whatsappArchiveCutoffNative = (nowMs: number, keepMs: number) =>
  nativeLibrary("messaging/whatsapp/whatsapp-archive").select("text", { op: "archiveCutoff", nowMs, keepMs });

const outDir = join(import.meta.dir, "..", ".openbot-build", "whatsapp-archive-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const KEEP = 90 * 24 * 60 * 60_000;
const cases: { name: string; nowMs: number }[] = [
  { name: "december", nowMs: Date.parse("2026-12-10T12:00:00.000Z") },
  { name: "january", nowMs: Date.parse("2026-01-15T08:30:00.000Z") },
  { name: "epoch-plus-keep", nowMs: KEEP },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = new Date(entry.nowMs - KEEP).toISOString();
  const native = whatsappArchiveCutoffNative(entry.nowMs, KEEP);
  results.push({ name: entry.name, pass: native === expected, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} whatsapp archive case(s) differ. See ${join(outDir, "report.json")}`);
}
