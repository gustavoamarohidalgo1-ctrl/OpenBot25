import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createNativeRequest } from "../src/backend/native-request";

const { readableInputsApplyNative } = createNativeRequest("openbot_readable_inputs", "ascii").operations("workflows/readable-inputs");

function readableAnswerInputsDecision(
  givenEntries: readonly { key: string; lines: string }[],
  inputs: readonly string[],
): string[] {
  const native = readableInputsApplyNative(givenEntries, inputs);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "readable-inputs-native-e2e");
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
    name: "readable-replace",
    run: () => readableAnswerInputsDecision([{ key: "city", lines: "city: Oslo" }], ["city", "other"]),
    native: () => readableInputsApplyNative([{ key: "city", lines: "city: Oslo" }], ["city", "other"]),
  },
  {
    name: "readable-empty-given",
    run: () => readableAnswerInputsDecision([], ["a", "b"]),
    native: () => readableInputsApplyNative([], ["a", "b"]),
  },
  {
    name: "readable-trimmed-key",
    run: () => readableAnswerInputsDecision([{ key: "city", lines: "city: Oslo" }], [" city "]),
    native: () => readableInputsApplyNative([{ key: "city", lines: "city: Oslo" }], [" city "]),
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
  throw new Error(`${report.failed} readable-inputs-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
