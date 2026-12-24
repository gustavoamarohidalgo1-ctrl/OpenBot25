import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { rustLogic } from "../src/backend/rust-logic";
import fixture from "./fixtures/messaging-rules-cases.json";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "messaging-rules-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const results: CaseResult[] = [];
const rules = rustLogic<Record<string, { input: object; output: unknown }>>("messagingRules");

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (cause) {
    results.push({ name, pass: false, detail: cause instanceof Error ? cause.message : String(cause) });
  }
}

for (const entry of fixture.rules) {
  check(entry.name, () => assert.deepEqual(rules(entry.op, entry.input), entry.expected));
}

check("unknown operation is refused", () => {
  assert.throws(() => rules("missingOperation", {}), /Native operation is unavailable: messagingRules\.missingOperation/u);
});

const failed = results.filter((result) => !result.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, passed: results.length - failed.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`messaging rules: ${results.length - failed.length}/${results.length} passed\n`);
for (const failure of failed) process.stderr.write(`${failure.name}: ${failure.detail ?? "failed"}\n`);
if (failed.length > 0) process.exitCode = 1;
