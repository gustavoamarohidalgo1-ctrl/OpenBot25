import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { attachmentLineNative } = nativeAdapter("attachment-line").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "attachment-line-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; fileName: string; mimeType: string; size: number }[] = [
  { name: "text-file", fileName: "notes.txt", mimeType: "text/plain", size: 120 },
  { name: "empty-file", fileName: "empty.bin", mimeType: "application/octet-stream", size: 0 },
  { name: "unicode-name", fileName: "café.png", mimeType: "image/png", size: 4096 },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = `[attachment: ${entry.fileName}; ${entry.mimeType}; ${entry.size} bytes]`;
  const native = attachmentLineNative(entry.fileName, entry.mimeType, entry.size);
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
  throw new Error(`${report.failed} attachment line case(s) differ. See ${join(outDir, "report.json")}`);
}
