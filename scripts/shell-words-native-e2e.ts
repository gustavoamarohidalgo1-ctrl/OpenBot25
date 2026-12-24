import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { stringArray } from "../src/backend/native-guards";
import { nativeAdapter } from "../src/backend/native-request";

const { shellWordsJson } = nativeAdapter("agent/thread-file-history").api;
function shellWordsNative(command: string): string[] | undefined {
  return stringArray(shellWordsJson.document<unknown[]>("array", command));
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "shell-words-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const native = shellWordsNative('cat \'my file.txt\' "say \\"hi\\"" done');
results.push({
  name: "shell-words",
  pass:
    Array.isArray(native) &&
    native[0] === "cat" &&
    native[1] === "my file.txt" &&
    native[2] === 'say "hi"' &&
    native[3] === "done",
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
  throw new Error(`${report.failed} shell words case(s) differ. See ${join(outDir, "report.json")}`);
}
