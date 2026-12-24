import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const seatbelt = nativeInlineAdapter("seatbelt-profile", "openbot_native_seatbelt_profile_v1");
const seatbeltNative = (op: string, input: object) => seatbelt.select("record", { op, ...input });

const outDir = join(import.meta.dir, "..", ".openbot-build", "more-state-paths-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const hermes = seatbeltNative("hermesStatePaths", { root: "/home/u/.hermes", installStates: "/states" });
results.push({
  name: "hermes-paths",
  pass:
    isDynamicRecord(hermes) &&
    Array.isArray(hermes.protected) &&
    hermes.protected.includes("/home/u/.hermes/config.yaml") &&
    Array.isArray(hermes.lockFilesIn) &&
    hermes.lockFilesIn[0] === "/states",
  nativeUsed: hermes !== undefined,
});
const cline = seatbeltNative("clineStatePaths", { input: {
    data: "/data",
    db: "/data/db",
    connectors: "/data/connectors",
    databases: ["/data/db/connectors.db"],
    sessionDir: "/data/sessions",
    globalSettings: "/data/settings/global-settings.json",
    mcpSettings: "/data/settings/cline_mcp_settings.json",
    connectorSettings: "/data/connectors/settings.json",
  } });
results.push({
  name: "cline-paths",
  pass:
    isDynamicRecord(cline) &&
    Array.isArray(cline.protected) &&
    cline.protected.includes("/data/db/connectors.db-wal") &&
    Array.isArray(cline.writable) &&
    cline.writable.includes("/data/sessions"),
  nativeUsed: cline !== undefined,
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
  throw new Error(`${report.failed} more state paths case(s) differ. See ${join(outDir, "report.json")}`);
}
