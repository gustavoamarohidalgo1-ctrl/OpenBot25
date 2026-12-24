import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeLibrary } from "../src/backend/native-request";
import { taskkillFailure } from "../src/backend/windows-process-tree";

const callNative = nativeLibrary("windows-process-tree");
const taskkillFailureNative = (code: unknown) => ({ code: callNative.answer("taskkillFailureCode", { code }) });
const taskkillCommandNative = (pid: number, systemRoot: string | null) =>
  callNative.answer("taskkillCommand", { pid, systemRoot });

const outDir = join(import.meta.dir, "..", ".openbot-build", "windows-process-tree-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly expected: unknown;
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
    name: "failure-numeric",
    expected: { code: 128 },
    run: () => taskkillFailure({ code: 128 }),
    native: () => taskkillFailureNative(128),
  },
  {
    name: "failure-string",
    expected: { code: "EPERM" },
    run: () => taskkillFailure({ code: "EPERM" }),
    native: () => taskkillFailureNative("EPERM"),
  },
  {
    name: "failure-bool",
    expected: { code: null },
    run: () => taskkillFailure({ code: true }),
    native: () => taskkillFailureNative(true),
  },
  {
    name: "failure-null-cause",
    expected: { code: null },
    run: () => taskkillFailure(null),
    native: () => taskkillFailureNative(null),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const pass = matches(entry.run(), entry.expected) && matches(native, entry.expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

const commands = [
  { name: "command-default-root", actual: taskkillCommandNative(42, null), expected: {"command":"C:\\Windows\\System32\\taskkill.exe","args":["/pid","42","/T","/F"]} },
  { name: "command-custom-root", actual: taskkillCommandNative(7, "D:\\Win NT"), expected: {"command":"D:\\Win NT\\System32\\taskkill.exe","args":["/pid","7","/T","/F"]} },
  { name: "command-trailing-slash", actual: taskkillCommandNative(9, "C:\\Windows\\"), expected: {"command":"C:\\Windows\\System32\\taskkill.exe","args":["/pid","9","/T","/F"]} },
];
for (const { name, actual, expected } of commands) {
  results.push({ name, pass: matches(actual, expected), nativeUsed: actual !== undefined });
}
const accentRoot = taskkillCommandNative(7, "D:\\Niño 👍");
results.push({
  name: "command-accent-root",
  pass: matches(accentRoot, { command: "D:\\Niño 👍\\System32\\taskkill.exe", args: ["/pid", "7", "/T", "/F"] }),
  nativeUsed: accentRoot !== undefined,
});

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
  throw new Error(`${report.failed} windows-process-tree case(s) differ. See ${join(outDir, "report.json")}`);
}
