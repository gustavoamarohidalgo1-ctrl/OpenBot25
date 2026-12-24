import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isClientBrowserCall } from "../src/backend/agent/client-browser-tools";

const outDir = join(import.meta.dir, "..", ".openbot-build", "client-browser-call-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];
function check(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: isDeepStrictEqual(actual, expected) });
}

const cases: ReadonlyArray<readonly [string, string, unknown, boolean]> = [
  ["open-chrome", "open", { browser: "chrome" }, true],
  ["open-other", "open", { browser: "safari" }, false],
  ["open-missing", "open", {}, false],
  ["navigate-tab", "navigate", { tabId: "chrome:abc:1" }, true],
  ["navigate-plain-tab", "navigate", { tabId: "tab-1" }, false],
  ["navigate-missing", "navigate", {}, false],
  ["non-record-null", "open", null, false],
  ["non-record-string", "navigate", "chrome:x", false],
];
for (const [name, tool, args, expected] of cases) check(name, isClientBrowserCall(tool, args), expected);

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} case(s) differ. See ${join(outDir, "report.json")}`);
}
