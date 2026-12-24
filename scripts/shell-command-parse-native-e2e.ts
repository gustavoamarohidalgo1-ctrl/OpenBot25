import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../src/backend/native-protocol-types";import { nativeAdapter } from "../src/backend/native-request";

const callNative20 = nativeAdapter("agent/shell-command-parse");
const { stripShellWrapperNative } = callNative20.api;
type ShellCommandParseNative = NativeRecord<"ShellCommandParseNative">;

const callNative = nativeAdapter("agent/shell-command-parse");

const PREFIX_WORDS = new Set(["sudo", "time", "nice", "command", "exec", "env", "nohup", "timeout", "&"]);
function shellCommandParseNative(
  line: string,
  prefixWords: readonly string[],
  setupPrograms: readonly string[],
): ShellCommandParseNative | null | undefined {
  const result = callNative.api.shellCommandParse(line, [...prefixWords], [...setupPrograms]);
  if (result === undefined) return undefined;
  if (result.value === null) return null;
  if (!isDynamicRecord(result.value)) return undefined;
  if (typeof result.value.program !== "string" || !Array.isArray(result.value.args)) return undefined;
  const args = result.value.args.filter((item): item is string => typeof item === "string");
  if (args.length !== result.value.args.length) return undefined;
  return { program: result.value.program, args };
}

const SETUP_PROGRAMS = new Set(["cd", "export", "set", "source", "set-location", "sl", "push-location", "pushd"]);

function commandParse(line: string): ShellCommandParseNative | null {
  const native = shellCommandParseNative(line, [...PREFIX_WORDS], [...SETUP_PROGRAMS]);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const SHELL_WRAPPER = /^(?:\S*\/)?(?:ba|z|da)?sh\s+-l?c\s+['"]?/u;

function stripShellWrapper(line: string): string {
  return stripShellWrapperNative(line.trim()) ?? line.trim().replace(SHELL_WRAPPER, "");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "shell-command-parse-native-e2e");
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
    name: "wrapper-bash",
    run: () => stripShellWrapper("bash -c 'ls'"),
    native: () => stripShellWrapperNative("bash -c 'ls'"),
  },
  {
    name: "wrapper-path",
    run: () => stripShellWrapper('/bin/zsh -lc "pwd"'),
    native: () => stripShellWrapperNative('/bin/zsh -lc "pwd"'),
  },
  {
    name: "wrapper-none",
    run: () => stripShellWrapper("ls -la"),
    native: () => stripShellWrapperNative("ls -la"),
  },
  {
    name: "parse-simple",
    run: () => commandParse("ls src"),
    native: () => shellCommandParseNative("ls src", ["sudo"], ["cd"]),
  },
  {
    name: "parse-prefix",
    run: () => commandParse("sudo cat notes.txt"),
    native: () => shellCommandParseNative("sudo cat notes.txt", ["sudo"], ["cd"]),
  },
  {
    name: "parse-setup-skip",
    run: () => commandParse("cd .. && ls"),
    native: () => shellCommandParseNative("cd .. && ls", ["sudo"], ["cd"]),
  },
  {
    name: "split-parts",
    run: () => commandParse("ls; pwd"),
    native: () => shellCommandParseNative("ls; pwd", ["sudo"], ["cd"]),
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
  throw new Error(`${report.failed} shell-command-parse-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
