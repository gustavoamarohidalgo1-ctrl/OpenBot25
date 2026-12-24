import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserPolicyOps = nativeInlineAdapter("browser-policy","openbot_native_browser_policy_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "request-headers-native-e2e");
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
  browserPolicyOps.browserRequestHeadersNative({
    headers: { "user-agent": "Old", "X-Custom": "1" },
    userAgentValue: "New UA",
    protocol: "https:",
    hostname: "example.com",
    clientHints: [
      ["Sec-CH-UA", '"Chromium";v="1"'],
      ["x-custom", "ignored"],
    ],
    highEntropyHints: [["Sec-CH-UA-Platform", '"Linux"']],
  }),
);
results.push({
  name: "request-headers",
  pass:
    isDynamicRecord(native) &&
    native["User-Agent"] === "New UA" &&
    !("user-agent" in native) &&
    native["Sec-CH-UA"] === '"Chromium";v="1"' &&
    native["Sec-CH-UA-Platform"] === '"Linux"' &&
    native["X-Custom"] === "1",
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
  throw new Error(`${report.failed} request headers case(s) differ. See ${join(outDir, "report.json")}`);
}
