import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const remainingMsNative = nativeAdapter("browser-remaining-time").required.remainingMsNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-remaining-time-native-e2e");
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
  { name: "remaining-positive", run: () => remainingMsNative(5000, 1200), expected: 3800 },
  { name: "remaining-negative", run: () => remainingMsNative(100, 250), expected: -150 },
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
  throw new Error(`${report.failed} browser-remaining-time case(s) differ. See ${join(outDir, "report.json")}`);
}
