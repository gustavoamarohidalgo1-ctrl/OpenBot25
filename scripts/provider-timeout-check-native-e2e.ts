import { nativeAdapter } from "../src/backend/native-request";
import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const callNative = nativeAdapter("agent/provider-timeout-check");
const { isProviderTimeoutDecisionNative } = callNative.required;


const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-timeout-check-native-e2e");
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
  { name: "codex-timeout", run: () => isProviderTimeoutDecisionNative(true, false, false), expected: true },
  { name: "request-timeout", run: () => isProviderTimeoutDecisionNative(false, false, true), expected: true },
  { name: "no-timeout", run: () => isProviderTimeoutDecisionNative(false, false, false), expected: false },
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
  throw new Error(`${report.failed} provider-timeout-check case(s) differ. See ${join(outDir, "report.json")}`);
}
