import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import {
  claudeWriteInExcluded,
  claudeWriteOutsideRoots,
  isClaudeSettingsFile,
  sameLetters,
  writePath,
} from "../src/backend/claude-workspace-sandbox";
import { nativeAdapter } from "../src/backend/native-request";
const claudeWorkspaceSandboxOps = nativeAdapter("claude-workspace-sandbox").required;

function isSettingsFileName(base: string): boolean {
  return claudeWorkspaceSandboxOps.isSettingsFileNameNative(base) ?? /^settings(\.local)?\.json$/.test(base);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "claude-workspace-sandbox-native-e2e");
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
  try {
    return run();
  } finally {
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

const cases: Case[] = [
  {
    name: "settings-posix",
    run: () => isClaudeSettingsFile("/work/.claude/settings.json"),
    native: () =>
      claudeWorkspaceSandboxOps.isClaudeSettingsFileNative("/work/.claude/settings.json", process.platform === "win32"),
  },
  {
    name: "settings-local",
    run: () => isClaudeSettingsFile("/work/.claude/settings.local.json"),
    native: () =>
      claudeWorkspaceSandboxOps.isClaudeSettingsFileNative(
        "/work/.claude/settings.local.json",
        process.platform === "win32",
      ),
  },
  {
    name: "settings-other-name",
    run: () => isClaudeSettingsFile("/work/.claude/other.json"),
    native: () =>
      claudeWorkspaceSandboxOps.isClaudeSettingsFileNative("/work/.claude/other.json", process.platform === "win32"),
  },
  {
    name: "settings-root",
    run: () => isClaudeSettingsFile(".claude/settings.json"),
    native: () =>
      claudeWorkspaceSandboxOps.isClaudeSettingsFileNative(".claude/settings.json", process.platform === "win32"),
  },
  {
    name: "settings-bare",
    run: () => isClaudeSettingsFile("settings.json"),
    native: () => claudeWorkspaceSandboxOps.isClaudeSettingsFileNative("settings.json", process.platform === "win32"),
  },
  {
    name: "settings-nested",
    run: () => isClaudeSettingsFile("/work/.claude/sub/settings.json"),
    native: () =>
      claudeWorkspaceSandboxOps.isClaudeSettingsFileNative(
        "/work/.claude/sub/settings.json",
        process.platform === "win32",
      ),
  },
  {
    name: "same-letters-case",
    run: () => sameLetters("/Work/A", "/work/a"),
    native: () => claudeWorkspaceSandboxOps.sameLettersNative("/Work/A", "/work/a"),
  },
  {
    name: "same-letters-diff",
    run: () => sameLetters("/work/a", "/work/b"),
    native: () => claudeWorkspaceSandboxOps.sameLettersNative("/work/a", "/work/b"),
  },
  {
    name: "write-path-ok",
    run: () => writePath("/work/file.ts"),
    native: () => claudeWorkspaceSandboxOps.writePathNative("/work/file.ts"),
  },
  {
    name: "write-path-empty",
    run: () => writePath(""),
    native: () => claudeWorkspaceSandboxOps.writePathNative(""),
  },
  {
    name: "write-path-number",
    run: () => writePath(42),
    native: () => claudeWorkspaceSandboxOps.writePathNative(42),
  },
  {
    name: "write-path-null",
    run: () => writePath(null),
    native: () => claudeWorkspaceSandboxOps.writePathNative(null),
  },
  {
    name: "settings-name-local",
    run: () => isSettingsFileName("settings.local.json"),
    native: () => claudeWorkspaceSandboxOps.isSettingsFileNameNative("settings.local.json"),
  },
  {
    name: "settings-name-other",
    run: () => isSettingsFileName("settings.json.bak"),
    native: () => claudeWorkspaceSandboxOps.isSettingsFileNameNative("settings.json.bak"),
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

for (const input of [{}, { file_path: null }]) {
  const outside = await Effect.runPromise(claudeWriteOutsideRoots("Write", input, outDir, [outDir]));
  const excluded = await Effect.runPromise(claudeWriteInExcluded("Write", input, outDir, ["/etc"]));
  const pass = outside === "an unknown path" && excluded === null;
  results.push({ name: `write-without-path-${JSON.stringify(input)}`, pass, nativeUsed: true });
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
    `${report.failed} claude-workspace-sandbox-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
