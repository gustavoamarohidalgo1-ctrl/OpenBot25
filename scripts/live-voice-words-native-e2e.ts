import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const liveVoiceClassifyOps = nativeAdapter("agent/live-voice-classify").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "live-voice-words-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; text: string; expected: string }[] = [
  { name: "plain", text: "Hello World", expected: "hello world" },
  { name: "punctuation", text: "Hello,  WORLD! Again...", expected: "hello world again" },
  { name: "digits", text: "call 123 now", expected: "call 123 now" },
  { name: "unicode", text: "Café — 日本", expected: "café 日本" },
  { name: "empty", text: "", expected: "" },
  { name: "symbols-only", text: "*** ---", expected: "" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = liveVoiceClassifyOps.requestWordsNative(entry.text);
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} live voice words case(s) differ. See ${join(outDir, "report.json")}`);
}
