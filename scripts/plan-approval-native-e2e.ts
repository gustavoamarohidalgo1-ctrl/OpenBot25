import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { planApprovalQuestion } from "../src/backend/agent/plan-approval";
import { nativeAdapter } from "../src/backend/native-request";

const planApprovalNative = nativeAdapter("agent/plan-approval").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "plan-approval-native-e2e");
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

function expectedDecision(planText: unknown): { kind: string; text: string } {
  const plan = typeof planText === "string" ? planText.trim() : "";
  const limit = INPUT_LIMITS.promptQuestion;
  if (!plan) return { kind: "empty", text: "" };
  if (plan.length > limit) return { kind: "truncated", text: `${plan.slice(0, limit - 1).replace(/\p{Surrogate}/gu, "")}…` };
  return { kind: "plain", text: plan };
}

interface PlanCase {
  readonly name: string;
  readonly input: unknown;
}

const cases: PlanCase[] = [
  { name: "short-plan", input: "Build a small tool." },
  { name: "trimmed-plan", input: "  Build a small tool.  \n" },
  { name: "empty-string", input: "" },
  { name: "whitespace-only", input: " \n\t " },
  { name: "null-input", input: null },
  { name: "undefined-input", input: undefined },
  { name: "number-input", input: 42 },
  { name: "boolean-input", input: true },
  { name: "object-input", input: { plan: "x" } },
  { name: "array-input", input: ["x"] },
  { name: "exactly-at-limit", input: "x".repeat(INPUT_LIMITS.promptQuestion) },
  { name: "one-over-limit", input: "x".repeat(INPUT_LIMITS.promptQuestion + 1) },
  { name: "long-plan", input: "a".repeat(5000) },
  { name: "padded-over-limit", input: `  ${"y".repeat(INPUT_LIMITS.promptQuestion + 10)}  ` },
  { name: "accents", input: "\u00a0\ufeffcafé plan “sí” e\u0301 \u3000" },
  { name: "emoji-at-limit", input: "👍".repeat(INPUT_LIMITS.promptQuestion / 2) },
  { name: "emoji-over-limit", input: "👍".repeat(INPUT_LIMITS.promptQuestion) },
  { name: "accents-over-limit", input: "ñ".repeat(INPUT_LIMITS.promptQuestion + 1) },
];

for (const entry of cases) {
  const expected = expectedDecision(entry.input);
  const native = planApprovalNative.planApprovalQuestion(
    typeof entry.input === "string" ? entry.input : null,
    INPUT_LIMITS.promptQuestion,
  );
  const question = planApprovalQuestion(entry.input).question;
  record(
    entry.name,
    same(native, expected) && (expected.kind === "empty" ? question !== "" : question === expected.text),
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
  throw new Error(`${report.failed} plan approval case(s) differ. See ${join(outDir, "report.json")}`);
}
