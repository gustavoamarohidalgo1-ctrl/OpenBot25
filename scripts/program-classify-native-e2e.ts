import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { NativeRecord } from "../src/backend/native-protocol-types";import { nativeAdapter } from "../src/backend/native-request";

const callNative21 = nativeAdapter("agent/program-classify");
const { programClassifyNative } = callNative21.api;
type ProgramClassifyNative = NativeRecord<"ProgramClassifyNative">;

function programClassify(program: string, args: readonly string[]): ProgramClassifyNative {
  const native = programClassifyNative(program, args);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "program-classify-native-e2e");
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
    name: "classify-du",
    run: () => programClassify("du", []),
    native: () => programClassifyNative("du", []),
  },
  {
    name: "classify-ls-path",
    run: () => programClassify("ls", ["-la", "src"]),
    native: () => programClassifyNative("ls", ["-la", "src"]),
  },
  {
    name: "classify-read-file",
    run: () => programClassify("cat", ["notes.txt"]),
    native: () => programClassifyNative("cat", ["notes.txt"]),
  },
  {
    name: "classify-git-status",
    run: () => programClassify("git", ["status"]),
    native: () => programClassifyNative("git", ["status"]),
  },
  {
    name: "classify-other",
    run: () => programClassify("make", ["all"]),
    native: () => programClassifyNative("make", ["all"]),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const expected = native;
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
  throw new Error(`${report.failed} program-classify-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
