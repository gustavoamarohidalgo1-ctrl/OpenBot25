import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const { openCodeWindowsShellEnvNative } = nativeAdapter("opencode-windows-shell").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "windows-shell-env-native-e2e");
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
  openCodeWindowsShellEnvNative({
    platform: "win32",
    hasShell: false,
    hasAlias: true,
    hasPwsh: false,
    windowsPowerShell: "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe",
    psExists: true,
  }),
);
results.push({
  name: "windows-shell-env",
  pass: isDynamicRecord(native) && typeof native.SHELL === "string" && native.SHELL.includes("powershell.exe"),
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
  throw new Error(`${report.failed} windows shell env case(s) differ. See ${join(outDir, "report.json")}`);
}
