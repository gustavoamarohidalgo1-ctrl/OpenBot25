import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter, nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "words-basic": [
    "hello",
    "world",
    "foo",
    "bar"
  ],
  "words-numbers": [
    "tool",
    "search",
    "42",
    "x"
  ],
  "words-empty": []
};

function callBridge<T>(a: string, b: string, c: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `${a}.${b}`, ...c }))));
}

let toolCatalog_ = JSON.parse("0");

function toolCatalogA<T>(b: string, c: DynamicRecord = {}): T {
  return callBridge<T>("workflowsLogic", b, c);
}

const toolCatalog$ = (i: number) => {
  if (!toolCatalog_) toolCatalog_ = toolCatalogA<string[]>("texts", { k: "t" });
  return toolCatalog_[i] ?? "";
};

function toolCatalogD<T>(a: string, b: DynamicRecord = {}): T {
  return callBridge<T>(toolCatalog$(30), a, b);
}

const words = (a: string): string[] => toolCatalogD<string[]>(toolCatalog$(59), { text: a });

const { splitWordsNative } = nativeAdapter("agent/word-split").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "word-split-native-e2e");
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
    name: "words-basic",
    run: () => words("Hello, World! foo-bar"),
    native: () => splitWordsNative("Hello, World! foo-bar"),
  },
  {
    name: "words-numbers",
    run: () => words("tool_search 42 x"),
    native: () => splitWordsNative("tool_search 42 x"),
  },
  {
    name: "words-empty",
    run: () => words("---"),
    native: () => splitWordsNative("---"),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = EXPECTED[entry.name];
  const native = entry.native();
  const wired = entry.run();
  const pass = matches(wired, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} word-split-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
