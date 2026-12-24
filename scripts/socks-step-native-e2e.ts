import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeAdapter } from "../src/backend/native-request";

const socksStepDecisionNative = nativeAdapter("browser-profiles/socks-step").required.socksStepDecisionNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "socks-step-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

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
  { name: "greeting-ok", run: () => socksStepDecisionNative(0, [5, 2]), expected: { action: "advance", consumed: 2 } },
  { name: "greeting-short", run: () => socksStepDecisionNative(0, [5]), expected: { action: "wait", consumed: 0 } },
  { name: "auth-refused", run: () => socksStepDecisionNative(1, [1, 1]), expected: { action: "signIn", consumed: 0 } },
  {
    name: "reply-ipv4",
    run: () => socksStepDecisionNative(2, [5, 0, 0, 1, 127, 0, 0, 1, 0, 80]),
    expected: { action: "advance", consumed: 10 },
  },
  { name: "reply-short", run: () => socksStepDecisionNative(2, [5, 0, 0, 1]), expected: { action: "wait", consumed: 0 } },
];

const results: CaseResult[] = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: matches(actual, expected), nativeUsed: actual !== undefined };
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
  throw new Error(`${report.failed} socks-step-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
