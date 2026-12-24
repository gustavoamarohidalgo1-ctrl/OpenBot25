import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import { HERMES_ACP_FLAVOR, MISTRAL_ACP_FLAVOR } from "../src/backend/acp-flavor";
import { mcpElicitationResult, promptQuestions, promptQuestionsProblem } from "../src/backend/agent/prompts";

const output = resolve(import.meta.dirname, "../.openbot-build/migration-defects-e2e");
const results: { name: string; failure: string | null }[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, failure: null });
  } catch (error) {
    results.push({ name, failure: error instanceof Error ? error.message : String(error) });
  }
}

const mistralErrors: { configSetUnsaved?(error: unknown): boolean } = MISTRAL_ACP_FLAVOR;
const refusal = (code: number, data: object, message = "x") => new RequestError(code, message, data);

check("hermes-session-busy", () => {
  assert.equal(HERMES_ACP_FLAVOR.sessionBusy?.(refusal(-32603, { details: "session_busy" })), true);
  assert.equal(HERMES_ACP_FLAVOR.sessionBusy?.(refusal(-32603, { details: "otro é" })), false);
  assert.equal(HERMES_ACP_FLAVOR.sessionBusy?.(new Error("session_busy")), false);
});
check("hermes-config-conflict", () => {
  assert.equal(HERMES_ACP_FLAVOR.configConflict?.(refusal(-32603, { details: "revision_conflict" })), true);
  assert.equal(HERMES_ACP_FLAVOR.configConflict?.(refusal(-32603, {})), false);
});
check("mistral-config-set-unsaved", () => {
  assert.equal(MISTRAL_ACP_FLAVOR.configSetUnsaved?.(refusal(-32602, {}, "cannot write config file")), true);
  assert.equal(MISTRAL_ACP_FLAVOR.configSetUnsaved?.(refusal(-32602, {})), false);
  assert.equal(mistralErrors.configSetUnsaved?.("texto"), false);
});
check("questions-that-are-not-a-list", () => {
  for (const params of [{ questions: "nope" }, { questions: null }, {}, undefined]) {
    assert.deepEqual(promptQuestions(params), []);
  }
  assert.equal(
    promptQuestionsProblem(promptQuestions({ questions: "nope" })),
    "questions must be a non-empty array of question objects, not text.",
  );
});
check("elicitation-number-answers", () => {
  const params = { requestedSchema: { type: "object", properties: { size: { type: "number" } }, required: ["size"] } };
  const sizes = ["abc", "0x10", "0b101", "0o17", "0x", "é", "Infinity", "12.5", " 7 "].map((answer) => {
    const result = mcpElicitationResult(params, { size: [answer] });
    assert.equal(result.action, "accept");
    return result.content?.size;
  });
  assert.deepEqual(sizes, ["abc", 16, 5, 15, "0x", "é", "Infinity", 12.5, 7]);
});

const failed = results.filter(({ failure }) => failure !== null);
await mkdir(output, { recursive: true });
await writeFile(
  join(output, "report.json"),
  `${JSON.stringify({ passed: failed.length === 0, total: results.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) {
  process.stderr.write(`${failed.map(({ name, failure }) => `${name}: ${failure}`).join("\n")}\n`);
  process.exit(1);
}
