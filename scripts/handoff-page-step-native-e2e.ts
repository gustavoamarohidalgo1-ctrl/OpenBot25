import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { handoffPageStepNative } = nativeAdapter("agent/handoff-page-step").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "handoff-page-step-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  { name: "page-partial", run: () => handoffPageStepNative(0, [100, 200, 300], 1000, 400), expected: {"consumed":3,"sizeAfter":600,"reached":false} },
  { name: "page-reached", run: () => handoffPageStepNative(900, [500, 500], 1000, 400), expected: {"consumed":1,"sizeAfter":1300,"reached":true} },
  { name: "page-capped", run: () => handoffPageStepNative(0, [10000], 1000, 400), expected: {"consumed":1,"sizeAfter":400,"reached":false} },
];

const results = cases.map((entry) => ({ name: entry.name, pass: matches(entry.run(), entry.expected) }));

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} handoff-page-step-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
