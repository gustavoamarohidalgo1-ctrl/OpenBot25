import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { promptResolutionAllNative } = nativeAdapter("agent/prompt-resolution").api;

import { promptResolution } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dir, "..", ".openbot-build", "prompt-resolution-native-e2e");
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
    name: "resolution-cancelled",
    run: () => promptResolution([{ id: "q1", header: "", question: "Color?", isSecret: false, options: null }], {}),
    native: () =>
      promptResolutionAllNative([{ id: "q1", header: "", question: "Color?", isSecret: false, options: null }], {}),
  },
  {
    name: "resolution-answered",
    run: () =>
      promptResolution([{ id: "q1", header: "", question: "Color?", isSecret: false, options: null }], {
        q1: ["red"],
      }),
    native: () =>
      promptResolutionAllNative([{ id: "q1", header: "", question: "Color?", isSecret: false, options: null }], {
        q1: ["red"],
      }),
  },
  {
    name: "resolution-secret",
    run: () =>
      promptResolution([{ id: "q1", header: "", question: "Key?", isSecret: true, options: null }], {
        q1: ["x"],
      }),
    native: () =>
      promptResolutionAllNative([{ id: "q1", header: "", question: "Key?", isSecret: true, options: null }], {
        q1: ["x"],
      }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = entry.native();
  const wired = entry.run();
  const pass = matches(wired, expected);
  results.push({ name: entry.name, pass, nativeUsed: expected !== undefined });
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
  throw new Error(`${report.failed} prompt-resolution-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
