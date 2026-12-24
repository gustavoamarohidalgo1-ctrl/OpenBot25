import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const toolResultNative = nativeInlineAdapter("agent/client-browser-tools","openbot_native_client_browser_tools_v1").api.toolResultNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "client-tool-result-native-e2e");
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
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check("tool-result-all", parseNative(toolResultNative({ tab: { id: "t1" }, text: "hello", image: "QUJD" })), [
  { type: "inputText", text: JSON.stringify({ tab: { id: "t1" } }) },
  { type: "inputText", text: "hello" },
  { type: "inputImage", imageUrl: "data:image/jpeg;base64,QUJD" },
]);
check("tool-result-empty", parseNative(toolResultNative({ tab: null, text: null, image: null })), []);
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
  throw new Error(`${report.failed} client tool result case(s) differ. See ${join(outDir, "report.json")}`);
}
