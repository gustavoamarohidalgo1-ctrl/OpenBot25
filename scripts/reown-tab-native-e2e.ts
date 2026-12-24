import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeAdapter } from "../src/backend/native-request";

const reownDecisionNative = nativeAdapter("reown-tab").required.reownDecisionNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "reown-tab-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly native: () => unknown;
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
  {
    name: "owner-missing",
    native: () => reownDecisionNative.from("a", "t", false, null, null),
    expected: { unchanged: true, ownerThreadId: "t", ownerAgentId: "a" },
  },
  {
    name: "owner-renamed",
    native: () => reownDecisionNative.from("a", "t", true, "b", "u"),
    expected: { unchanged: false, ownerThreadId: "u", ownerAgentId: "b" },
  },
  {
    name: "spanish-session",
    native: () => reownDecisionNative.from("a", "sesión 😀", true, "a", "sesión 😀"),
    expected: { unchanged: true, ownerThreadId: "sesión 😀", ownerAgentId: "a" },
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  results.push({ name: entry.name, pass: matches(native, entry.expected), nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} reown-tab-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
