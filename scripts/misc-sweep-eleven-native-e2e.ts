import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeCall, nativeInlineAdapter } from "../src/backend/native-request";

const antigravityUsageOps = nativeInlineAdapter("antigravity-usage", "openbot_native_antigravity_usage_v1").api;
const conversationSnapshotsOps = nativeInlineAdapter(
  "conversation-snapshots",
  "openbot_native_conversation_snapshots_v1",
).api;
const redaction = nativeCall("openbot_native_mcp_redaction_v1");
const secretValuesNative = (entries: readonly unknown[]) =>
  redaction<{ values: string[] }>({ op: "secretValues", entries }).values;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eleven-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(results, "bucket-family-gemini", antigravityUsageOps.bucketFamilyNative("gemini-3-pro", "Gemini"), {
  key: "gemini",
  fallbackName: "Gemini",
  models: ["gemini"],
});
push(results, "bucket-family-other", antigravityUsageOps.bucketFamilyNative("custom-thing", " Work "), {
  key: "other:Work",
  fallbackName: "Work",
  models: [],
});

push(
  results,
  "provider-message-identity",
  parsed(
    conversationSnapshotsOps.providerMessageIdentityNative({
      turnId: "t1",
      itemType: "agentMessage",
      text: "hi",
      image: { model: "img", resolution: "1024", aspectRatio: "1:1" },
      video: null,
    }),
  ),
  ["t1", "agentMessage", "hi", { model: "img", resolution: null, aspectRatio: null }],
);

push(
  results,
  "secret-values",
  secretValuesNative([
    { envValues: ["abcd", "xy"], headerValues: ["headerval"], urlValues: ["tokenvalue"] },
    { envValues: ["abcd"], headerValues: [], urlValues: [] },
  ]),
  ["abcd", "headerval", "tokenvalue"],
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
  throw new Error(`${report.failed} misc sweep eleven case(s) differ. See ${join(outDir, "report.json")}`);
}
