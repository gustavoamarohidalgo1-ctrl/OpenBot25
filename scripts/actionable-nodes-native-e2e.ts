import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserCdpSnapshotOps = nativeInlineAdapter("browser-cdp-snapshot","openbot_native_browser_cdp_snapshot_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "actionable-nodes-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const native = browserCdpSnapshotOps.actionableNodesNative({
  limit: 5,
  maxScannedNodes: 10000,
  roles: ["button", "link"],
  skipHidden: "SKIPCODE",
});
results.push({
  name: "actionable-nodes",
  pass:
    native !== undefined &&
    native.includes('const roles = new Set(["button","link"]);') &&
    native.includes("const limit = 5;") &&
    native.includes("scanned < 10000") &&
    native.includes("SKIPCODE") &&
    native.endsWith("})()"),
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
  throw new Error(`${report.failed} actionable nodes case(s) differ. See ${join(outDir, "report.json")}`);
}
