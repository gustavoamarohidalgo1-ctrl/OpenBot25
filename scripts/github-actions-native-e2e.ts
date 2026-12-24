import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isRepeatableGitHubActionNative } from "../src/backend/workflows/github-actions-native";
import { isRepeatableGitHubAction } from "../src/backend/workflows/workflow-github-api";

const outDir = join(import.meta.dir, "..", ".openbot-build", "github-actions-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly action: string;
  readonly expected: boolean;
}

const cases: Case[] = [
  { name: "label-add", action: "label.add", expected: true },
  { name: "label-remove", action: "label.remove", expected: true },
  { name: "assign", action: "assign", expected: true },
  { name: "review-request", action: "review.request", expected: true },
  { name: "close", action: "close", expected: true },
  { name: "reopen", action: "reopen", expected: true },
  { name: "comment", action: "comment", expected: false },
  { name: "review", action: "review", expected: false },
  { name: "label", action: "label", expected: false },
  { name: "unknown", action: "foo.bar", expected: false },
  { name: "empty", action: "", expected: false },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = isRepeatableGitHubActionNative(entry.action);
  const pass = native === entry.expected && isRepeatableGitHubAction(entry.action) === entry.expected;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} github actions case(s) differ. See ${join(outDir, "report.json")}`);
}
