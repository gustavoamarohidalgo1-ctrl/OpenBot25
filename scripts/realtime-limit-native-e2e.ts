import { nativeLibrary } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { hasZeroRealtimeLimit } from "../src/backend/agent/realtime-limit";

const callNative = nativeLibrary("agent/realtime-limit");
function hasZeroRealtimeLimitNative(): boolean | undefined { if (process.platform !== "linux")
    return undefined; return callNative.select("boolean", { op: "hasZeroRealtimeLimit" }); }

const outDir = join(import.meta.dir, "..", ".openbot-build", "realtime-limit-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases = [{ name: "current-host" }];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = hasZeroRealtimeLimitNative();
  const isLinux = process.platform === "linux";
  results.push({
    name: entry.name,
    pass: hasZeroRealtimeLimit() === (native ?? false) && (native !== undefined) === isLinux,
    nativeUsed: native !== undefined,
  });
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
  throw new Error(`${report.failed} realtime limit case(s) differ. See ${join(outDir, "report.json")}`);
}
