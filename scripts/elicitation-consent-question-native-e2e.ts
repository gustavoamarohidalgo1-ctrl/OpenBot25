import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { MCP_ELICITATION_DECISION_QUESTION_ID } from "@openbot/contracts/ipc";
import { nativeAdapter } from "../src/backend/native-request";

const { elicitationConsentQuestionAllNative } = nativeAdapter("agent/elicitation-consent-question").api;

import { elicitationConsentQuestion } from "../src/backend/agent/prompts";

const outDir = join(import.meta.dir, "..", ".openbot-build", "elicitation-consent-question-native-e2e");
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
    name: "consent-basic",
    run: () => elicitationConsentQuestion({ message: "Allow access?" }, "My Plugin"),
    native: () =>
      elicitationConsentQuestionAllNative({
        message: "Allow access?",
        subject: "My Plugin",
        persistAlways: false,
        headerLimit: INPUT_LIMITS.promptHeader,
        questionLimit: INPUT_LIMITS.promptQuestion,
        decisionId: MCP_ELICITATION_DECISION_QUESTION_ID,
        allowOnce: "Allow once",
        allowAlways: "Always allow",
        decline: "Don't allow",
      }),
  },
  {
    name: "consent-persist",
    run: () => elicitationConsentQuestion({ message: "Allow?", _meta: { persist: ["always"] } }, null),
    native: () =>
      elicitationConsentQuestionAllNative({
        message: "Allow?",
        subject: "this plugin",
        persistAlways: true,
        headerLimit: INPUT_LIMITS.promptHeader,
        questionLimit: INPUT_LIMITS.promptQuestion,
        decisionId: MCP_ELICITATION_DECISION_QUESTION_ID,
        allowOnce: "Allow once",
        allowAlways: "Always allow",
        decline: "Don't allow",
      }),
  },
  {
    name: "consent-empty",
    run: () => elicitationConsentQuestion({ message: "  " }, null),
    native: () =>
      elicitationConsentQuestionAllNative({
        message: "  ",
        subject: "this plugin",
        persistAlways: false,
        headerLimit: INPUT_LIMITS.promptHeader,
        questionLimit: INPUT_LIMITS.promptQuestion,
        decisionId: MCP_ELICITATION_DECISION_QUESTION_ID,
        allowOnce: "Allow once",
        allowAlways: "Always allow",
        decline: "Don't allow",
      }),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const pass = matches(wired, native);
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
  throw new Error(
    `${report.failed} elicitation-consent-question-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
