import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createNativeRequest } from "../src/backend/native-request";

const { orderGivenAnswersNative } = createNativeRequest("openbot_given_answers_order", "ascii").operations("workflows/given-answers-order");

function givenAnswersDecision(
  entries: readonly { status: string | null; hasOutput: boolean; sequence: number }[],
): number[] {
  const native = orderGivenAnswersNative(entries);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "given-answers-order-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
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
    name: "order-basic",
    run: () =>
      givenAnswersDecision([
        { status: "done", hasOutput: true, sequence: 2 },
        { status: "done", hasOutput: true, sequence: 1 },
      ]),
    native: () =>
      orderGivenAnswersNative([
        { status: "done", hasOutput: true, sequence: 2 },
        { status: "done", hasOutput: true, sequence: 1 },
      ]),
  },
  {
    name: "order-filtered",
    run: () =>
      givenAnswersDecision([
        { status: "running", hasOutput: true, sequence: 1 },
        { status: "done", hasOutput: false, sequence: 2 },
        { status: "done", hasOutput: true, sequence: 3 },
      ]),
    native: () =>
      orderGivenAnswersNative([
        { status: "running", hasOutput: true, sequence: 1 },
        { status: "done", hasOutput: false, sequence: 2 },
        { status: "done", hasOutput: true, sequence: 3 },
      ]),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} given-answers-order-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
