import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { UsageTokens } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { isNumber } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const usageCollectionOps = nativeInlineAdapter("agent/usage-collection", "openbot_native_usage_collection_v1").api;
const callNative = nativeAdapter("agent/usage-collection");
function acpTokensNative(value: DynamicRecord): UsageTokens | undefined {
  return callNative.api.acpTokens(
    value.inputTokens,
    value.cachedReadTokens ?? 0,
    value.cachedWriteTokens ?? 0,
    value.outputTokens,
  );
}
function rawTokensNative(values: NativeRecord<"RawTokensInput">): UsageTokens | undefined {
  return callNative.api.rawTokens(values.input, values.cached, values.creation, values.output);
}
function tokenFieldsOf(tokens: UsageTokens): UsageTokens | undefined {
  for (const field of ["uncachedInput", "cachedInput", "cacheCreation", "output"] as const) {
    const value = tokens[field];
    if (value !== null && (!isNumber(value) || !Number.isFinite(value))) return undefined;
  }
  return {
    uncachedInput: tokens.uncachedInput,
    cachedInput: tokens.cachedInput,
    cacheCreation: tokens.cacheCreation,
    output: tokens.output,
  };
}

function earlierTokensNative(total: UsageTokens, recent: UsageTokens): UsageTokens | undefined {
  const totalFields = tokenFieldsOf(total);
  const recentFields = tokenFieldsOf(recent);
  if (totalFields === undefined || recentFields === undefined) return undefined;
  return callNative.api.earlier(totalFields, recentFields);
}

function sumTokensNative(tokens: UsageTokens): number | null | undefined {
  const fields = tokenFieldsOf(tokens);
  if (fields === undefined) return undefined;
  return callNative.api.sumTokens(fields);
}

function beforeTokensNative(total: UsageTokens, last: UsageTokens): UsageTokens | null | undefined {
  const totalFields = tokenFieldsOf(total);
  const lastFields = tokenFieldsOf(last);
  if (totalFields === undefined || lastFields === undefined) return undefined;
  return callNative.api.before(totalFields, lastFields);
}

function codexTokensNative(breakdown: DynamicRecord | null): UsageTokens | null | undefined {
  return callNative.api.codexTokens(
    breakdown !== null,
    breakdown?.inputTokens,
    breakdown?.cachedInputTokens,
    breakdown?.cacheWriteInputTokens,
    breakdown?.outputTokens,
  );
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "usage-collection-native-e2e");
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

const countCases: Array<{ value: unknown; expected: number | null }> = [
  { value: 5, expected: 5 },
  { value: 0, expected: 0 },
  { value: -1, expected: null },
  { value: 1.5, expected: null },
  { value: "5", expected: null },
  { value: null, expected: null },
  { value: true, expected: null },
  { value: 9007199254740991, expected: 9007199254740991 },
  { value: 9007199254740992, expected: null },
];

for (const entry of countCases) {
  const native = usageCollectionOps.usageCountNative(entry.value);
  record(`count:${String(entry.value)}`, native === entry.expected, native !== undefined);
}

const costCases: Array<{ value: unknown; expected: number | null }> = [
  { value: 0, expected: 0 },
  { value: 1.25, expected: 1.25 },
  { value: -1, expected: null },
  { value: "1.25", expected: null },
  { value: null, expected: null },
  { value: Number.POSITIVE_INFINITY, expected: null },
];

for (const entry of costCases) {
  const native = usageCollectionOps.usageCostNative(entry.value);
  record(`cost:${String(entry.value)}`, native === entry.expected, native !== undefined);
}

function tokensOf(
  uncachedInput: number | null,
  cachedInput: number | null,
  cacheCreation: number | null,
  output: number | null,
): UsageTokens {
  return { uncachedInput, cachedInput, cacheCreation, output };
}

const acpCases: Array<{ name: string; value: { [key: string]: unknown }; expected: UsageTokens }> = [
  {
    name: "full",
    value: { inputTokens: 100, cachedReadTokens: 30, cachedWriteTokens: 20, outputTokens: 50 },
    expected: tokensOf(50, 30, 20, 50),
  },
  {
    name: "defaults-zero",
    value: { inputTokens: 100, outputTokens: 50 },
    expected: tokensOf(100, 0, 0, 50),
  },
  {
    name: "input-too-small",
    value: { inputTokens: 40, cachedReadTokens: 30, cachedWriteTokens: 20, outputTokens: 50 },
    expected: tokensOf(null, 30, 20, 50),
  },
  {
    name: "missing-input",
    value: { outputTokens: 50 },
    expected: tokensOf(null, 0, 0, 50),
  },
  {
    name: "string-counts",
    value: { inputTokens: "100", cachedReadTokens: 30, cachedWriteTokens: 20, outputTokens: "50" },
    expected: tokensOf(null, 30, 20, null),
  },
];

for (const entry of acpCases) {
  const native = acpTokensNative(entry.value);
  record(`acp:${entry.name}`, same(native, entry.expected), native !== undefined);
}

const codexCases: Array<{
  name: string;
  value: { [key: string]: unknown } | null;
  expected: UsageTokens | null;
}> = [
  { name: "null-breakdown", value: null, expected: null },
  {
    name: "full",
    value: { inputTokens: 100, cachedInputTokens: 30, cacheWriteInputTokens: 20, outputTokens: 50 },
    expected: tokensOf(50, 30, 20, 50),
  },
  {
    name: "written-default-zero",
    value: { inputTokens: 100, cachedInputTokens: 30, outputTokens: 50 },
    expected: tokensOf(70, 30, 0, 50),
  },
  {
    name: "cached-plus-written-over-input",
    value: { inputTokens: 40, cachedInputTokens: 30, cacheWriteInputTokens: 20, outputTokens: 50 },
    expected: tokensOf(null, 30, 20, 50),
  },
  {
    name: "missing-input",
    value: { cachedInputTokens: 30, outputTokens: 50 },
    expected: tokensOf(null, 30, 0, 50),
  },
];

for (const entry of codexCases) {
  const native = codexTokensNative(entry.value);
  record(`codex:${entry.name}`, same(native, entry.expected), native !== undefined);
}

const raw = rawTokensNative({ input: 10, cached: "x", creation: undefined, output: 3 });
record("raw:mixed", same(raw, tokensOf(10, null, null, 3)), raw !== undefined);

const beforeOk = beforeTokensNative(tokensOf(100, 50, 10, 40), tokensOf(30, 20, 5, 15));
record("before:ok", same(beforeOk, tokensOf(70, 30, 5, 25)), beforeOk !== undefined);
const beforeNegative = beforeTokensNative(tokensOf(100, 50, 10, 40), tokensOf(30, 20, 5, 41));
record("before:negative-diff", beforeNegative === null, beforeNegative !== undefined);
const beforeNull = beforeTokensNative(tokensOf(null, 50, 10, 40), tokensOf(30, 20, 5, 15));
record("before:null-field", beforeNull === null, beforeNull !== undefined);

record(
  "sum:ok",
  sumTokensNative(tokensOf(10, 20, 30, 999)) === 60,
  sumTokensNative(tokensOf(10, 20, 30, 999)) !== undefined,
);
record(
  "sum:null-input",
  sumTokensNative(tokensOf(null, 20, 30, 1)) === null,
  sumTokensNative(tokensOf(null, 20, 30, 1)) !== undefined,
);
record(
  "sum:null-output-ok",
  sumTokensNative(tokensOf(1, 2, 3, null)) === 6,
  sumTokensNative(tokensOf(1, 2, 3, null)) !== undefined,
);

const earlierClamped = earlierTokensNative(tokensOf(100, 50, 10, 40), tokensOf(130, 20, null, 40));
record("earlier:clamp-and-null", same(earlierClamped, tokensOf(0, 30, null, 0)), earlierClamped !== undefined);

const choiceCases: Array<{
  name: string;
  input: Parameters<typeof usageCollectionOps.claudeTurnModelChoiceNative>[0];
  expected: string;
}> = [
  {
    name: "direct",
    input: { directPresent: true, plainDiffers: true, plainInModels: false, fallbackPresent: true },
    expected: "model",
  },
  {
    name: "plain-fallback",
    input: { directPresent: false, plainDiffers: true, plainInModels: false, fallbackPresent: true },
    expected: "plain",
  },
  {
    name: "plain-in-models-blocks",
    input: { directPresent: false, plainDiffers: true, plainInModels: true, fallbackPresent: true },
    expected: "none",
  },
  {
    name: "same-name-no-fallback",
    input: { directPresent: false, plainDiffers: false, plainInModels: false, fallbackPresent: true },
    expected: "none",
  },
  {
    name: "fallback-missing",
    input: { directPresent: false, plainDiffers: true, plainInModels: false, fallbackPresent: false },
    expected: "none",
  },
];

for (const entry of choiceCases) {
  const native = usageCollectionOps.claudeTurnModelChoiceNative(entry.input);
  record(`turn-model:${entry.name}`, native === entry.expected, native !== undefined);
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
  throw new Error(`${report.failed} usage collection case(s) differ. See ${join(outDir, "report.json")}`);
}
