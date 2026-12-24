import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const seatbelt = nativeInlineAdapter("seatbelt-profile", "openbot_native_seatbelt_profile_v1");
const seatbeltNative = (op: string, input: object) => seatbelt.select("record", { op, ...input });

const outDir = join(import.meta.dir, "..", ".openbot-build", "confine-target-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const native = seatbeltNative("confineTarget", {
    canConfine: true,
    sandboxExists: true,
    sandboxExec: "/usr/bin/sandbox-exec",
    profile: "(version 1)",
    target: { command: "ls", args: ["-la"] },
  });
results.push({
  name: "confine-target",
  pass:
    isDynamicRecord(native) &&
    native.command === "/usr/bin/sandbox-exec" &&
    Array.isArray(native.args) &&
    native.args.join(" ") === "-p (version 1) ls -la" &&
    native.windowsVerbatimArguments === false,
  nativeUsed: native !== undefined,
});
const blocked = seatbeltNative("confineTarget", {
    canConfine: false,
    sandboxExists: false,
    sandboxExec: "/usr/bin/sandbox-exec",
    profile: "",
    target: { command: "ls", args: [] },
  });
results.push({
  name: "confine-target-blocked",
  pass: isDynamicRecord(blocked) && blocked.error === "macOnly",
  nativeUsed: blocked !== undefined,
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
  throw new Error(`${report.failed} confine target case(s) differ. See ${join(outDir, "report.json")}`);
}
