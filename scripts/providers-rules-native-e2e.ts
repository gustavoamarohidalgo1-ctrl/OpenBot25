import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { KeyOnlyProviderId } from "@openbot/contracts/agent-providers";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { nativeLibrary } from "../src/backend/native-request";
import { piFailureCause, piFailureText } from "../src/backend/pi-shared";
import cases from "./fixtures/providers-rules-cases.json";

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const KEY_PROVIDERS: readonly KeyOnlyProviderId[] = ["openrouter", "deepseek", "inception"];
const outDir = join(import.meta.dirname, "..", ".openbot-build", "providers-rules-native-e2e");
const callBridge = nativeLibrary("backend/bridge");
const results: CaseResult[] = [];

function check(name: string, run: () => unknown, expected: unknown): void {
  try {
    const actual = JSON.stringify(run());
    const wanted = JSON.stringify(expected);
    results.push(
      actual === wanted
        ? { name, pass: true }
        : { name, pass: false, detail: `expected ${wanted}, got ${actual}` },
    );
  } catch (error) {
    results.push({ name, pass: false, detail: String(error) });
  }
}

function operationValue(op: string, input: DynamicRecord): unknown {
  const reply = callBridge({ op: `providerRules.${op}`, input });
  return isDynamicRecord(reply) ? reply.value : undefined;
}

function failureProvider(name: string): "pi" | KeyOnlyProviderId {
  return KEY_PROVIDERS.find((provider) => provider === name) ?? "pi";
}

for (const [index, item] of cases.operations.entries())
  check(`${item.op} ${index}`, () => operationValue(item.op, item.input), item.expected);

for (const [index, item] of cases.texts.entries()) {
  const provider = failureProvider(item.provider);
  check(
    `piFailureText ${index}`,
    () =>
      piFailureText(
        item.message,
        provider,
        (text) => text,
        () => "small",
      ),
    item.text,
  );
  check(`piFailureCause ${index}`, () => piFailureCause(item.message), item.cause);
}

const failed = results.filter((result) => !result.pass);
const operations = [...new Set(cases.operations.map((item) => item.op))].filter(isString).sort();
mkdirSync(outDir, { recursive: true });
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ operations, passed: results.length - failed.length, failed: failed.length, results }, null, 2)}\n`,
);
console.log(`${results.length - failed.length} passed, ${failed.length} failed`);
for (const failure of failed) console.error(`${failure.name}: ${failure.detail ?? ""}`);
if (failed.length > 0 || results.length === 0) process.exitCode = 1;
