import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { ConversationPlan } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import {
  continuationPlan,
  leavesWorkUndone,
  PlanContinuation,
  type TurnPlanMark,
  waitsForUser,
} from "../src/backend/agent/plan-continuation";

const OUT = resolve(import.meta.dirname, "../.openbot-build/plan-continuation-parity-e2e");
const CHILD_ENV = "PLAN_CONTINUATION_PARITY_CHILD";

function libraryFile():
  | "openbot_plan_continuation.dll"
  | "libopenbot_plan_continuation.dylib"
  | "libopenbot_plan_continuation.so" {
  if (process.platform === "win32") return "openbot_plan_continuation.dll";
  if (process.platform === "darwin") return "libopenbot_plan_continuation.dylib";
  return "libopenbot_plan_continuation.so";
}

interface WaitsCase {
  readonly name: string;
  readonly answer: string | undefined;
  readonly expected?: boolean;
}

const CASES: readonly WaitsCase[] = [
  { name: "undefined", answer: undefined, expected: false },
  { name: "empty", answer: "", expected: false },
  { name: "shall-i-continue", answer: "Done. Shall I continue?", expected: false },
  { name: "plain-question", answer: "What is the file name?", expected: true },
  { name: "should-i-keep-going", answer: "Should I keep going with the next steps?", expected: false },
  { name: "do-you-want-me-to", answer: "Do you want me to carry on?", expected: false },
  { name: "want-me-to-move-on", answer: "Want me to move on to the rest?", expected: false },
  { name: "ok-to-continue", answer: "Ok to continue?", expected: false },
  { name: "bare-continue", answer: "Continue?", expected: false },
  { name: "continue-step-number", answer: "Shall I continue with step 3?", expected: false },
  { name: "continue-rest-of-plan", answer: "Shall I continue with the rest of the plan?", expected: false },
  { name: "ill-wait", answer: "I'll wait for you.", expected: true },
  { name: "let-me-pause", answer: "Let me pause here.", expected: true },
  { name: "i-will-now-hold", answer: "I will now hold the change.", expected: true },
  { name: "waiting-on-your", answer: "Waiting on your reply.", expected: true },
  { name: "waiting-for-you", answer: "I'm waiting for you to confirm.", expected: true },
  { name: "statement-done", answer: "The tests pass now.", expected: false },
  { name: "last-line-statement", answer: "Working on it.\nLet me check the next file.", expected: false },
  { name: "last-line-question", answer: "Working on it.\nWhat should I do next?", expected: true },
  { name: "markdown-question", answer: "**What is it?**", expected: true },
  { name: "trailing-newlines", answer: "Done   \n\n", expected: false },
  { name: "question-no-continue-verb", answer: "What should I do next?", expected: true },
  { name: "can-i-go-on", answer: "Can I go on?", expected: false },
  { name: "may-i-carry-on", answer: "May I carry on with the remaining items?", expected: false },
  { name: "would-you-like-me-to", answer: "Would you like me to keep going?", expected: false },
  { name: "non-ascii-fallback", answer: "¿Qué sigue?" },
  { name: "fullwidth-question-fallback", answer: "What？" },
  { name: "curly-apostrophe-fallback", answer: "I’ll wait here." },
];

interface CaseResult {
  readonly name: string;
  readonly waits: boolean;
}

function runNativeCases(): CaseResult[] {
  return CASES.map((entry) => ({ name: entry.name, waits: waitsForUser(entry.answer) }));
}

function runChildDisabled(): CaseResult[] {
  const env: NodeJS.ProcessEnv = { ...process.env, [CHILD_ENV]: "1", OPENBOT_PLAN_CONTINUATION_DISABLED: "1" };
  const child = spawnSync(process.execPath, [resolve(import.meta.dirname, "plan-continuation-parity-e2e.ts")], {
    env,
    encoding: "utf8",
    timeout: 120_000,
  });
  assert.equal(child.status, 0, `disabled child failed: ${child.stderr}`);
  const lines = child.stdout.trim().split("\n").filter(Boolean);
  const last = lines.at(-1);
  assert.ok(last, "disabled child produced no output");
  const parsed = JSON.parse(last);
  assert.ok(isDynamicRecord(parsed) && Array.isArray(parsed.results), "disabled child output shape");
  return parsed.results;
}

const PLAN_FIXTURE: ConversationPlan = {
  explanation: "Plan",
  steps: [{ id: "s1", text: "Step one", status: "pending" }],
};

const PLAN_CASES: readonly {
  readonly name: string;
  readonly plan: ConversationPlan | null;
  readonly mark: TurnPlanMark | undefined;
}[] = [
  { name: "plan-null-cleared", plan: null, mark: "cleared" },
  { name: "plan-null-untracked", plan: null, mark: "untracked" },
  { name: "plan-null-no-mark", plan: null, mark: undefined },
  { name: "plan-present-cleared", plan: PLAN_FIXTURE, mark: "cleared" },
  { name: "plan-present-untracked", plan: PLAN_FIXTURE, mark: "untracked" },
  { name: "plan-present-no-mark", plan: PLAN_FIXTURE, mark: undefined },
  { name: "plan-empty-cleared", plan: { explanation: null, steps: [] }, mark: "cleared" },
];

const LEAVES_CASES: readonly { readonly name: string; readonly answer: string | undefined }[] = [
  { name: "leaves-undefined", answer: undefined },
  { name: "leaves-empty", answer: "" },
  { name: "leaves-will-fix", answer: "I will fix the parser tomorrow." },
  { name: "leaves-will-wait", answer: "I will wait for your reply." },
  { name: "leaves-explain-earlier-only", answer: "I will explain the result. The migration is ready now." },
  { name: "leaves-explain-closing", answer: "The migration is ready. I will explain the result tomorrow." },
  { name: "leaves-not-applied-yet", answer: "I have not applied the fix yet." },
  { name: "leaves-nothing-applied-yet", answer: "Nothing has been applied yet." },
  { name: "leaves-pt-negation-admits", answer: "Ainda não apliquei a correção." },
  { name: "leaves-pt-promise", answer: "Vou aplicar a correção amanhã." },
  { name: "leaves-pt-negated-promise", answer: "Eu não vou aplicar a correção." },
  { name: "leaves-list-closing", answer: "I will fix these:\n- parser\n- tests" },
  { name: "leaves-question-waits", answer: "What should I do next?" },
  { name: "leaves-nothing-suffix-stripped", answer: "Done.\nNothing else needed from you." },
  { name: "leaves-star-bullets", answer: "Done so far\n* parser\n* tests" },
  { name: "leaves-plain-done", answer: "The migration is ready now." },
  { name: "leaves-too-long", answer: "x".repeat(1300) },
  { name: "leaves-talk-then-promise", answer: "Let me explain briefly. I will update the tests next." },
  { name: "leaves-deixa-promise", answer: "Deixa-me aplicar a correção." },
  { name: "leaves-cr-gate", answer: "I will fix it.\r\nDone." },
];

const STOPPED_CASES: readonly { readonly name: string; readonly answer: string | undefined }[] = [
  { name: "stopped-undefined", answer: undefined },
  { name: "stopped-empty", answer: "" },
  { name: "stopped-asks-continue", answer: "Shall I continue with the next steps?" },
  { name: "stopped-asks-carry-on", answer: "Do you want me to move on?" },
  { name: "stopped-names-let-me-now", answer: "Let me now check the file." },
  { name: "stopped-names-now-i-will", answer: "Now I will open the file." },
  { name: "stopped-names-next", answer: "Next, I will run the tests." },
  { name: "stopped-names-wait-blocked", answer: "Let me now wait here." },
  { name: "stopped-announce-run", answer: "Let me run the tests." },
  { name: "stopped-announce-fix", answer: "I will fix the parser." },
  { name: "stopped-announce-ok", answer: "Ok, let me check the file." },
  { name: "stopped-announce-wait-blocked", answer: "I will wait for you." },
  { name: "stopped-announce-tomorrow-blocked", answer: "Let me run the tests tomorrow." },
  { name: "stopped-announce-after-you-blocked", answer: "I will fix it after you confirm." },
  { name: "stopped-announce-consult", answer: "Let me consult the docs." },
  { name: "stopped-announce-consult-with-blocked", answer: "Let me consult with the team." },
  { name: "stopped-states-checking", answer: "I am checking the file." },
  { name: "stopped-states-running-late", answer: "I am running late for the meeting." },
  { name: "stopped-states-ellipsis", answer: "Checking the file\u2026" },
  { name: "stopped-states-dots", answer: "Checking the file..." },
  { name: "stopped-does-now", answer: "Running the tests now." },
  { name: "stopped-does-retry", answer: "Retrying with the new key." },
  { name: "stopped-does-restart", answer: "Restarting with the new config." },
  { name: "stopped-does-starting-to", answer: "Starting with the tests now." },
  { name: "stopped-nothing-suffix", answer: "Let me run the tests. Nothing else needed from you." },
  { name: "stopped-pt-vou", answer: "Vou verificar os testes." },
  { name: "stopped-pt-estou", answer: "Estou verificando os testes." },
  { name: "stopped-pt-deixa", answer: "Deixa-me aplicar a correção." },
  { name: "stopped-pt-deixa-eu", answer: "Deixa eu verificar os testes." },
  { name: "stopped-pt-gerund", answer: "Verificando os testes." },
  { name: "stopped-pt-amanha-blocked", answer: "Vou aplicar a correção amanhã." },
  { name: "stopped-pt-looking-your-blocked", answer: "Procurando sua resposta." },
  { name: "stopped-too-long", answer: "y".repeat(401) },
  { name: "stopped-names-in-tail", answer: `${"x".repeat(300)} Let me now run the tests.` },
  { name: "stopped-names-outside-tail", answer: `Let me now run the tests. ${"x".repeat(300)} Done.` },
  { name: "stopped-plain-done", answer: "The tests pass now." },
  { name: "stopped-explain-not-work", answer: "I will explain the result." },
  { name: "stopped-astral-gate", answer: "Let me run the tests \u{1F680}." },
  { name: "stopped-cr-gate", answer: "Let me run the tests.\r\nDone." },
];

function stoppedViaConsider(answer: string | undefined): boolean {
  const continuation = new PlanContinuation({ limit: 2 });
  const result = continuation.consider({
    agentId: "agent-1",
    taskId: null,
    deliveryIds: ["delivery-1"],
    plan: null,
    earlierPlan: null,
    answer,
    worked: true,
  });
  return result !== null && result.kind === "nextStep";
}

async function main(): Promise<void> {
  if (process.env[CHILD_ENV] === "1") {
    process.stdout.write(`${JSON.stringify({ results: runNativeCases() })}\n`);
    return;
  }
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_PLAN_CONTINUATION_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `plan continuation library not found at ${libraryPath}`);

  const names: string[] = [];
  for (const entry of CASES) {
    process.env.OPENBOT_PLAN_CONTINUATION_DISABLED = "1";
    const expected = waitsForUser(entry.answer);
    delete process.env.OPENBOT_PLAN_CONTINUATION_DISABLED;
    if (entry.expected !== undefined) assert.equal(expected, entry.expected, `${entry.name} fixture expectation`);
    assert.equal(waitsForUser(entry.answer), expected, `${entry.name} native differs`);
    names.push(entry.name);
  }

  for (const entry of PLAN_CASES) {
    process.env.OPENBOT_PLAN_CONTINUATION_DISABLED = "1";
    const expected = continuationPlan(entry.plan, entry.mark);
    delete process.env.OPENBOT_PLAN_CONTINUATION_DISABLED;
    assert.deepEqual(continuationPlan(entry.plan, entry.mark), expected, `${entry.name} native differs`);
    names.push(entry.name);
  }

  for (const entry of LEAVES_CASES) {
    process.env.OPENBOT_PLAN_CONTINUATION_DISABLED = "1";
    const expected = leavesWorkUndone(entry.answer);
    delete process.env.OPENBOT_PLAN_CONTINUATION_DISABLED;
    assert.equal(leavesWorkUndone(entry.answer), expected, `${entry.name} native differs`);
    names.push(entry.name);
  }

  for (const entry of STOPPED_CASES) {
    process.env.OPENBOT_PLAN_CONTINUATION_DISABLED = "1";
    const expected = stoppedViaConsider(entry.answer);
    delete process.env.OPENBOT_PLAN_CONTINUATION_DISABLED;
    assert.equal(stoppedViaConsider(entry.answer), expected, `${entry.name} native differs`);
    names.push(entry.name);
  }

  const nativeResults = runNativeCases();
  const disabledResults = runChildDisabled();
  assert.deepEqual(disabledResults, nativeResults, "native and disabled results differ");
  names.push("disabled-fallback");

  const report = { ok: true, libraryPath, cases: names, scenariosEqual: true };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, scenariosEqual: true, cases: names })}\n`);
  process.exit(0);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
