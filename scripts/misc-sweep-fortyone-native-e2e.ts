import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
const liveVoiceClassifyOps = nativeAdapter("agent/live-voice-classify").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fortyone-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "quiet-end-wait-silent",
  turnLifecycleOps.quietEndCheckNative({
    stopKills: false,
    silentForMs: 1000,
    sinceCallMs: 2000,
    quietForMs: 30000,
    quietEndMaxMs: 120000,
    openToolsCount: 0,
    hasAttention: false,
    repeated: false,
  }),
  { action: "waitSilent", waitMs: 29000 },
);
push(
  results,
  "quiet-end-stop",
  turnLifecycleOps.quietEndCheckNative({
    stopKills: false,
    silentForMs: 31000,
    sinceCallMs: 40000,
    quietForMs: 30000,
    quietEndMaxMs: 120000,
    openToolsCount: 0,
    hasAttention: false,
    repeated: true,
  }),
  { action: "stop", logKind: "repeated" },
);
push(
  results,
  "live-notification-sdp",
  liveVoiceClassifyOps.liveNotificationNative({
    hasSession: true,
    isRealtime: true,
    threadMatches: true,
    method: "thread/realtime/sdp",
    sdp: "v=0",
    role: null,
    text: null,
    final: false,
  }),
  "sdp",
);
push(
  results,
  "live-notification-transcript",
  liveVoiceClassifyOps.liveNotificationNative({
    hasSession: true,
    isRealtime: true,
    threadMatches: true,
    method: "thread/realtime/transcript/delta",
    sdp: null,
    role: "user",
    text: "hel",
    final: false,
  }),
  "transcript",
);
push(
  results,
  "live-notification-ignore",
  liveVoiceClassifyOps.liveNotificationNative({
    hasSession: true,
    isRealtime: false,
    threadMatches: true,
    method: "other",
    sdp: null,
    role: null,
    text: null,
    final: false,
  }),
  "ignore",
);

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
  throw new Error(`${report.failed} misc sweep fortyone case(s) differ. See ${join(outDir, "report.json")}`);
}
