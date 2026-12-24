import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const cliCodeLoginOps = nativeInlineAdapter("agent/cli-code-login", "openbot_native_cli_code_login_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "cli-code-prompt-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | null | undefined): object | string | null | undefined {
  return text === undefined || text === null ? text : JSON.parse(text);
}
const results: CaseResult[] = [];
const link = parseNative(
  cliCodeLoginOps.parseCliCodePromptNative({
    flow: "link",
    text: "Open https://example.com/login?x=1 now",
    deviceEvent: null,
    confirmCode: null,
    enterCode: null,
  }),
);
results.push({
  name: "link-flow",
  pass: isDynamicRecord(link) && link.flow === "link" && link.verificationUrl === "https://example.com/login?x=1",
  nativeUsed: link !== undefined && link !== null,
});
const paste = parseNative(
  cliCodeLoginOps.parseCliCodePromptNative({
    flow: "paste",
    text: "paste the authorization code at https://example.com/paste ",
    deviceEvent: null,
    confirmCode: null,
    enterCode: null,
  }),
);
results.push({
  name: "paste-flow",
  pass: isDynamicRecord(paste) && paste.flow === "paste",
  nativeUsed: paste !== undefined && paste !== null,
});
const device = parseNative(
  cliCodeLoginOps.parseCliCodePromptNative({
    flow: "device",
    text: "code ABCD-EFGH https://example.com/device?user_code=ABCD ",
    deviceEvent: null,
    confirmCode: "ABCD-EFGH",
    enterCode: null,
  }),
);
results.push({
  name: "device-flow",
  pass:
    isDynamicRecord(device) &&
    device.userCode === "ABCD-EFGH" &&
    device.verificationUrl === "https://example.com/device" &&
    device.verificationUrlComplete === "https://example.com/device?user_code=ABCD",
  nativeUsed: device !== undefined && device !== null,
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
  throw new Error(`${report.failed} cli code prompt case(s) differ. See ${join(outDir, "report.json")}`);
}
