import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { nativeAdapter } from "../src/backend/native-request";

const { elicitationFieldQuestionsAllNative } = nativeAdapter("agent/elicitation-field-questions").api;

import { elicitationFieldQuestions } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dir, "..", ".openbot-build", "elicitation-field-questions-native-e2e");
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
    name: "field-questions-one",
    run: () =>
      elicitationFieldQuestions(
        {
          message: "Need info",
          requestedSchema: { properties: { color: { type: "string", title: "Color", description: "Pick a color" } } },
        },
        "Plugin",
      ),
    native: () =>
      elicitationFieldQuestionsAllNative(
        [
          {
            id: "color",
            header: "Color",
            question: "Pick a color",
            detail: "Need info",
            isSecret: false,
            options: null,
          },
        ],
        INPUT_LIMITS.promptHeader,
        INPUT_LIMITS.promptQuestion,
      ),
  },
  {
    name: "field-questions-empty",
    run: () => elicitationFieldQuestions({ requestedSchema: { properties: {} } }, "Plugin"),
    native: () => elicitationFieldQuestionsAllNative([], INPUT_LIMITS.promptHeader, INPUT_LIMITS.promptQuestion),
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
  throw new Error(
    `${report.failed} elicitation-field-questions-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
