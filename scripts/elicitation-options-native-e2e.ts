import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { nativeAdapter } from "../src/backend/native-request";

const callNative24 = nativeAdapter("agent/elicitation-options");
const operations = callNative24.api;
const elicitationOptionsOps = operations;

import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { commandText, promptQuestions } from "../src/backend/agent/prompts";

function elicitationOptionsDecision(property: DynamicRecord): Array<{ label: string; description: string }> | null {
  const native = elicitationOptionsOps.elicitationOptionsAllNative(
    property,
    INPUT_LIMITS.promptOptionDescription,
    INPUT_LIMITS.promptOptionLabel,
  );
  if (native !== undefined) {
    if (native === null) return null;
    return native.map((entry) => ({ label: entry.label, description: entry.description }));
  }
  throw new Error("Native operation is unavailable.");
}

function mapOptions(
  entries: { label: string; description: string }[] | null | undefined,
): { label: string; description: string }[] | null | undefined {
  if (entries === null || entries === undefined) return entries;
  return entries.map((entry) => ({ label: entry.label, description: entry.description }));
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "elicitation-options-native-e2e");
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
    name: "options-enum",
    run: () => elicitationOptionsDecision({ enum: ["a", "b"] }),
    native: () =>
      mapOptions(
        elicitationOptionsOps.elicitationOptionsAllNative(
          { enum: ["a", "b"] },
          INPUT_LIMITS.promptOptionDescription,
          INPUT_LIMITS.promptOptionLabel,
        ),
      ),
  },
  {
    name: "options-boolean",
    run: () => elicitationOptionsDecision({ type: "boolean" }),
    native: () =>
      mapOptions(
        elicitationOptionsOps.elicitationOptionsAllNative(
          { type: "boolean" },
          INPUT_LIMITS.promptOptionDescription,
          INPUT_LIMITS.promptOptionLabel,
        ),
      ),
  },
  {
    name: "options-oneof",
    run: () =>
      elicitationOptionsDecision({
        oneOf: [{ const: "x1", title: "Choice One", description: "First" }, { const: "x2" }],
      }),
    native: () =>
      mapOptions(
        elicitationOptionsOps.elicitationOptionsAllNative(
          {
            oneOf: [{ const: "x1", title: "Choice One", description: "First" }, { const: "x2" }],
          },
          INPUT_LIMITS.promptOptionDescription,
          INPUT_LIMITS.promptOptionLabel,
        ),
      ),
  },
  {
    name: "options-none",
    run: () => elicitationOptionsDecision({ type: "string" }),
    native: () =>
      mapOptions(
        elicitationOptionsOps.elicitationOptionsAllNative(
          { type: "string" },
          INPUT_LIMITS.promptOptionDescription,
          INPUT_LIMITS.promptOptionLabel,
        ),
      ),
  },
  {
    name: "prompt-questions-basic",
    run: () =>
      promptQuestions({
        questions: [
          { id: "q1", header: "H", question: "Color?", isSecret: false, options: [{ label: "Red", description: "" }] },
        ],
      }),
    native: () =>
      elicitationOptionsOps.promptQuestionsAllNative([
        {
          id: "q1",
          generatedId: "unused",
          header: "H",
          question: "Color?",
          detail: null,
          isSecret: false,
          options: [{ label: "Red", description: "" }],
          multiSelect: false,
        },
      ]),
  },
  {
    name: "command-text-parts",
    run: () => commandText({ command: ["ls", "-la"] }),
    native: () =>
      elicitationOptionsOps.commandTextAllNative({ isRecord: true, commandString: null, commandParts: ["ls", "-la"] }),
  },
  {
    name: "command-text-missing",
    run: () => commandText({}),
    native: () =>
      elicitationOptionsOps.commandTextAllNative({ isRecord: true, commandString: null, commandParts: null }),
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
  throw new Error(`${report.failed} elicitation-options-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
