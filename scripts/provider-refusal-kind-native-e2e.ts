import { agentChoice } from "../src/backend/agent/agent-catalog";
import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { type CauseCode, classifyFailure } from "@openbot/telemetry";
import { isSpentBalanceDiagnostic } from "../src/backend/agent/provider-diagnostics";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeLibrary } from "../src/backend/native-request";

function workflowErrorText(code: string | null | undefined, reason?: string | null): string | undefined { const message = agentChoice("workflowMessage", code); if (message)
    return sourceText(message); if (reason === undefined || reason === null)
    return undefined; const detailed = agentChoice("workflowReason", code); return detailed ? sourceText(detailed, { reason }) : undefined; }

const callNative = nativeLibrary("agent/provider-refusal-kind");

function providerRefusalKindNative(input: NativeRecord<"ProviderRefusalKindInput">): string | null | undefined {
  const result = callNative({ op: "providerRefusalKindAll", ...input });
  if (result === undefined) return undefined;
  if (result.value === null) return null;
  if (!isDynamicRecord(result.value) || typeof result.value.code !== "string") return undefined;
  return result.value.code;
}

function refusalFor(failure: Error | null, reason: string | null): string | null {
  const said = failure?.cause instanceof Error ? failure.cause : null;
  const found: CauseCode = said ? classifyFailure(said) : "unknown";
  const fields = {
    hasCause: said !== null,
    found,
    spentBalance: said ? isSpentBalanceDiagnostic(said.message) : false,
    hasReason: Boolean(reason),
  };
  const code = providerRefusalKindNative(fields);
  if (code === "none" || !said) return null;
  const text = workflowErrorText(code, reason ?? "");
  if (text !== undefined) return text;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-refusal-kind-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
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
    name: "refusal-permission",
    run: () => refusalFor(new Error("x", { cause: new Error("permission denied") }), "reason here"),
    expected: sourceText("error.workflow.modelRefusedReason", { reason: "reason here" }),
  },
  {
    name: "refusal-no-cause",
    run: () => refusalFor(new Error("x"), null),
    expected: null,
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  results.push({ name: entry.name, pass: matches(entry.run(), entry.expected), nativeUsed: true });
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
    `${report.failed} provider-refusal-kind-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
