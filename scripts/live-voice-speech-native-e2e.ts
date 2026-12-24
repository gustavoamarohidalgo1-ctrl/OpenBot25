import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, wellFormedJson } from "../src/backend/native-request";

const voice = nativeAdapter("agent/live-voice-classify");
const liveVoiceClassifyOps = voice.api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "live-voice-speech-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: { name: string; byteLen: number; limit: number; expected: boolean }[] = [
  { name: "empty", byteLen: 0, limit: 600, expected: true },
  { name: "at-limit", byteLen: 600, limit: 600, expected: true },
  { name: "over-limit", byteLen: 601, limit: 600, expected: false },
  { name: "large", byteLen: 5000, limit: 600, expected: false },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = liveVoiceClassifyOps.speechVerbatimNative(entry.byteLen, entry.limit);
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
}
const texts = [
  { name: "above-first-buffer", text: "José 😀 ".repeat(200_000) },
  { name: "half-emoji", text: "cut \ud83d and \ude00 end" },
  { name: "escaped-backslash", text: "C:\\ud83d \\\\ud83d 👍🏽" },
];
for (const { name, text } of texts) {
  const shown = voice.read<string>("text", { op: "summaryFallback", text });
  results.push({ name, pass: shown === Buffer.from(text).toString(), nativeUsed: true });
}
for (const [name, json, expected] of [
  ["escaped-pair", String.raw`"\ud83d\ude00 \uD83D\uDE00"`, "😀 😀"],
  ["escaped-halves", String.raw`"\ud83d\ud83d\ude00 \uDE00"`, "\ufffd😀 \ufffd"],
  ["escaped-text", String.raw`"\\ud83d \\\ud83d"`, "\\ud83d \\\ufffd"],
] as const)
  results.push({ name, pass: JSON.parse(wellFormedJson(json)) === expected, nativeUsed: false });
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
  throw new Error(`${report.failed} live voice speech case(s) differ. See ${join(outDir, "report.json")}`);
}
