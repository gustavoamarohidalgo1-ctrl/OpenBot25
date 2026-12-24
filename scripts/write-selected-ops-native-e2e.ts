import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
const claudeHistoryOps = nativeAdapter("claude-history").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "write-selected-ops-native-e2e");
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
  claudeHistoryOps.writeSelectedOpsNative({
    kind: "preserved",
    ids: ["a", "b"],
    anchor: "anchor-1",
    existsFlags: [true, true],
    head: null,
    tail: null,
    existsHead: false,
  }),
);
results.push({
  name: "preserved-ops",
  pass:
    Array.isArray(native) &&
    native.length === 3 &&
    typeof native[0] === "object" &&
    native[0] !== null &&
    "op" in native[0] &&
    native[0].op === "setParent" &&
    native[0].parent === "anchor-1" &&
    native[2].op === "rewrite" &&
    native[2].parent === "b",
  nativeUsed: native !== undefined,
});
const missing = parseNative(
  claudeHistoryOps.writeSelectedOpsNative({
    kind: "preserved",
    ids: ["a"],
    anchor: "anchor-1",
    existsFlags: [false],
    head: null,
    tail: null,
    existsHead: false,
  }),
);
results.push({
  name: "preserved-missing",
  pass: Array.isArray(missing) && missing.length === 0,
  nativeUsed: missing !== undefined,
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
  throw new Error(`${report.failed} write selected ops case(s) differ. See ${join(outDir, "report.json")}`);
}
