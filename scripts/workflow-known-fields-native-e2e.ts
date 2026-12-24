import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative22 = nativeAdapter("workflows/workflow-known-fields");
const operations = callNative22.api;
const workflowKnownFieldsOps = operations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-known-fields-native-e2e");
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

function withDisabled<T>(run: () => T): T {
  process.env.OPENBOT_WORKFLOW_KNOWN_FIELDS_DISABLED = "1";
  try {
    return run();
  } finally {
    delete process.env.OPENBOT_WORKFLOW_KNOWN_FIELDS_DISABLED;
  }
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

function typeScriptDecision(input: {
  op: number;
  names: readonly string[];
  fields: Readonly<Record<string, string>>;
  knownFields: readonly { name: string; values: readonly string[] }[];
}): string | null {
  const unknown = input.knownFields.find((field) => input.names.includes(field.name));
  if (!unknown) return null;
  return `Op ${input.op}: ${unknown.name} "${String(input.fields[unknown.name])}" is unknown. Set ${unknown.name} to one of: ${unknown.values.join(", ")}.`;
}

const input = {
  op: 3,
  names: ["provider", "model"],
  fields: { provider: "bogus", model: "gpt-9" },
  knownFields: [
    { name: "provider", values: ["openai", "anthropic"] },
    { name: "model", values: ["gpt-5"] },
  ],
};

const cases: Case[] = [
  {
    name: "unknown-provider",
    run: () => typeScriptDecision(input),
    native: () => workflowKnownFieldsOps.workflowKnownFieldAllNative(input),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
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
    `${report.failed} workflow-known-fields-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
