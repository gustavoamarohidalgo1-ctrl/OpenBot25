import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationPlan } from "@openbot/contracts/ipc";
import { planFromNotification } from "../src/backend/agent/plan-updates";

import { nativeInlineAdapter } from "../src/backend/native-request";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "plan:valid-plan": {
    explanation: "Why this plan",
    steps: [
      {
        id: "0",
        text: "One",
        activeText: "Doing one",
        status: "completed"
      },
      {
        id: "1",
        text: "Two",
        status: "inProgress"
      },
      {
        id: "2",
        text: "Three",
        status: "inProgress"
      },
      {
        id: "3",
        text: "Four",
        status: "pending"
      },
      {
        id: "4",
        text: "Five",
        status: "pending"
      }
    ]
  },
  "plan:missing-plan": null,
  "plan:plan-not-array": null,
  "plan:params-null": null,
  "plan:params-string": null,
  "plan:params-array": null,
  "plan:params-number": null,
  "plan:junk-entries": {
    explanation: null,
    steps: [
      {
        id: "3",
        text: "Ok",
        status: "completed"
      }
    ]
  },
  "plan:explanation-nonstring": {
    explanation: null,
    steps: [
      {
        id: "0",
        text: "A",
        status: "pending"
      }
    ]
  },
  "plan:empty-plan": null,
  "plan:nonascii-step": {
    explanation: null,
    steps: [
      {
        id: "0",
        text: "café step",
        status: "pending"
      }
    ]
  }
};

const callNative = nativeInlineAdapter("agent/plan-updates", "openbot_native_plan_updates_v1");

const planUpdatesNativePlan = callNative.api;

function planFromNotificationNative(params: unknown): ConversationPlan | null | undefined {
  const result = planUpdatesNativePlan.planFromNotification(params);
  if (!result)
    return undefined;
  if (result.kind === "null")
    return null;
  return { explanation: result.explanation, steps: result.steps };
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "plan-updates-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface DecodeCase {
  readonly name: string;
  readonly input: unknown;
  readonly nativeExpected: boolean;
}

const planCases: DecodeCase[] = [
  {
    name: "valid-plan",
    input: {
      explanation: "Why this plan",
      plan: [
        { step: "One", status: "completed", activeText: "Doing one" },
        { step: "Two", status: "in_progress" },
        { step: "Three", status: "inProgress" },
        { step: "Four", status: "weird" },
        { step: "Five" },
      ],
    },
    nativeExpected: true,
  },
  { name: "missing-plan", input: { explanation: "x" }, nativeExpected: true },
  { name: "plan-not-array", input: { plan: "no" }, nativeExpected: true },
  { name: "params-null", input: null, nativeExpected: true },
  { name: "params-string", input: "str", nativeExpected: true },
  { name: "params-array", input: [1], nativeExpected: true },
  { name: "params-number", input: 42, nativeExpected: true },
  {
    name: "junk-entries",
    input: { plan: [42, { status: "completed" }, { step: 7 }, { step: "Ok", status: "completed", activeText: "" }] },
    nativeExpected: true,
  },
  {
    name: "explanation-nonstring",
    input: { plan: [{ step: "A" }], explanation: 5 },
    nativeExpected: true,
  },
  { name: "empty-plan", input: { explanation: "x", plan: [] }, nativeExpected: true },
  {
    name: "nonascii-step",
    input: { plan: [{ step: "café step", status: "pending" }] },
    nativeExpected: true,
  },
];

for (const entry of planCases) {
  const expected = EXPECTED[`plan:${entry.name}`];
  const native = planFromNotificationNative(entry.input);
  record(
    `plan:${entry.name}`,
    same(planFromNotification(entry.input), expected) &&
      (entry.nativeExpected ? native !== undefined : native === undefined),
    native !== undefined,
  );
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
  throw new Error(`${report.failed} plan updates case(s) differ. See ${join(outDir, "report.json")}`);
}
