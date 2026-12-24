import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
const claudeHistoryOps = nativeAdapter("claude-history").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "build-index-params-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  claudeHistoryOps.buildIndexParamsNative({
    parsed: {
      uuid: "u1",
      type: "user",
      parentUuid: "p1",
      timestamp: "2026-01-01T00:00:00.000Z",
      session_id: "sess-1",
      parentToolUseId: null,
      parentAgentId: "agent-1",
      isSidechain: true,
      isMeta: false,
      teamName: null,
      subtype: null,
      compactMetadata: { a: 1 },
    },
    offset: 120,
    byteLength: 45,
    visibleUser: true,
  }),
);
results.push({
  name: "build-index-params",
  pass:
    Array.isArray(native) &&
    native[0] === "u1" &&
    native[2] === 120 &&
    native[6] === "sess-1" &&
    native[9] === 1 &&
    native[13] === '{"a":1}' &&
    native[14] === 1,
  nativeUsed: native !== undefined,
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
  throw new Error(`${report.failed} build index params case(s) differ. See ${join(outDir, "report.json")}`);
}
