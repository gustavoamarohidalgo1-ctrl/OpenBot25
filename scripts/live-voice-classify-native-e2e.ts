import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const liveVoiceClassifyOps = nativeAdapter("agent/live-voice-classify").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "live-voice-classify-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface KindCase {
  readonly name: string;
  readonly message: string;
  readonly otherAccounts: boolean;
  readonly expected: string;
}

const kindCases: KindCase[] = [
  { name: "unauthorized-single", message: "status 401 Unauthorized", otherAccounts: false, expected: "signIn" },
  { name: "unauthorized-other", message: "status 401 Unauthorized", otherAccounts: true, expected: "chooseAccount" },
  {
    name: "not-found",
    message: "status 404 POST /realtime/calls failed",
    otherAccounts: false,
    expected: "unavailable",
  },
  { name: "forbidden", message: "realtime websocket status 403 Forbidden", otherAccounts: false, expected: "refused" },
  { name: "other", message: "something else happened", otherAccounts: false, expected: "" },
];

const lostCases: { name: string; message: string; expected: boolean }[] = [
  { name: "disconnected", message: "stream disconnected before completion: error", expected: true },
  { name: "transport-closed", message: "transport_closed", expected: true },
  { name: "with-content-filter", message: "content_filter stream disconnected before completion", expected: false },
  { name: "unrelated", message: "all good here", expected: false },
];
const results: CaseResult[] = [];
for (const entry of kindCases) {
  const native = liveVoiceClassifyOps.voicePlainKindNative(entry.message, entry.otherAccounts);
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
}
for (const entry of lostCases) {
  const native = liveVoiceClassifyOps.voiceConnectionLostNative(entry.message);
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
  throw new Error(`${report.failed} live voice classify case(s) differ. See ${join(outDir, "report.json")}`);
}
