import { nativeLibrary } from "../src/backend/native-request";
import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const browserInputActionAllNative = (tool: string, args: unknown) =>
  nativeLibrary("agent/browser-input-action")({ op: "browserInputActionAll", tool, args })?.value;

function browserInputActionDecision(tool: string, args: Parameters<typeof browserInputActionAllNative>[1]) {
  const native = browserInputActionAllNative(tool, args);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-input-action-native-e2e");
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
    name: "input-scroll-zero",
    run: () => browserInputActionDecision("scroll", {}),
    native: () => browserInputActionAllNative("scroll", {}),
    expected: { name: "scroll", target: null, error: "scroll requires deltaX or deltaY." },
  },
  {
    name: "input-type-mode-no-target",
    run: () => browserInputActionDecision("type", { mode: "append" }),
    native: () => browserInputActionAllNative("type", { mode: "append" }),
    expected: { name: "type", target: null, error: "type mode requires a target." },
  },
  {
    name: "input-select-option",
    run: () => browserInputActionDecision("select_option", { target: "t1" }),
    native: () => browserInputActionAllNative("select_option", { target: "t1" }),
    expected: { name: "select-option", target: "t1", error: null },
  },
  {
    name: "input-type-spanish",
    run: () => browserInputActionDecision("type", { target: "“Año”", text: "¿Qué tal? 😀 e\u0301\u00a0" }),
    native: () => browserInputActionAllNative("type", { target: "“Año”", text: "¿Qué tal? 😀 e\u0301\u00a0" }),
    expected: { name: "type", target: "“Año”", error: null },
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  results.push({
    name: entry.name,
    pass: matches(entry.run(), entry.expected) && matches(native, entry.expected),
    nativeUsed: native !== undefined,
  });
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
    `${report.failed} browser-input-action-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
