import { nativeInlineAdapter } from "../src/backend/native-request";
import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Effect } from "effect";
import { ROUTINE_CHECK_SCRIPT_FOLDER, runRoutineCheckScript } from "../src/backend/agent/routine-check-script";
import type { RoutineCheckScriptRun } from "../src/backend/agent/routine-check-script-types";

const callNative = nativeInlineAdapter("agent/routine-check-script", "openbot_native_routine_check_script_v1");
const { routineCheckScriptSaysSkipNative } = callNative.api;

function routineScriptEnvironmentNative(
  entries: readonly { name: string; value: string }[],
  agentId: string,
  routineId: string,
  scheduledFor: string,
): Array<[string, string]> | undefined {
  if (typeof agentId !== "string" || typeof routineId !== "string" || typeof scheduledFor !== "string") {
    return undefined;
  }
  for (const entry of entries) {
    if (typeof entry.name !== "string" || typeof entry.value !== "string") return undefined;
  }
  return callNative.api.scriptEnv(entries, agentId, routineId, scheduledFor);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-check-script-native-e2e");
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

const skipCases: Array<{ name: string; stdout: string; expected: boolean }> = [
  { name: "false-last", stdout: 'noise\n{"wakeAgent":false}\n', expected: true },
  { name: "true-last", stdout: '{"wakeAgent":false}\n{"wakeAgent":true}\n', expected: false },
  { name: "spaced-json", stdout: '  {"wakeAgent": false}  \n\n', expected: true },
  { name: "crlf", stdout: 'line\r\n{"wakeAgent":false}\r\n', expected: true },
  { name: "empty-stdout", stdout: "", expected: false },
  { name: "blank-lines", stdout: "\n\n  \n", expected: false },
  { name: "plain-text", stdout: "all good\n", expected: false },
  { name: "wake-zero", stdout: '{"wakeAgent":0}', expected: false },
  { name: "wake-string", stdout: '{"wakeAgent":"false"}', expected: false },
  { name: "wake-missing", stdout: '{"other":false}', expected: false },
  { name: "array-json", stdout: "[false]", expected: false },
  { name: "invalid-json", stdout: "{wakeAgent:false}", expected: false },
  { name: "extra-keys", stdout: '{"wakeAgent":false,"note":"x"}', expected: true },
  { name: "duplicate-keys-last-false", stdout: '{"wakeAgent":true,"wakeAgent":false}', expected: true },
];

for (const entry of skipCases) {
  const native = routineCheckScriptSaysSkipNative(entry.stdout);
  record(`skip:${entry.name}`, native === entry.expected, native !== undefined);
}

const envPairs = routineScriptEnvironmentNative(
  [
    { name: "PATH", value: "/bin" },
    { name: "HOME", value: "/home/test" },
  ],
  "agent-1",
  "routine-1",
  "2026-01-01T00:00:00.000Z",
);
record(
  "env:pairs",
  same(envPairs, [
    ["PATH", "/bin"],
    ["HOME", "/home/test"],
    ["OPENBOT_AGENT_ID", "agent-1"],
    ["OPENBOT_ROUTINE_ID", "routine-1"],
    ["OPENBOT_ROUTINE_SCHEDULED_FOR", "2026-01-01T00:00:00.000Z"],
  ]),
  envPairs !== undefined,
);

const envEmpty = routineScriptEnvironmentNative([], "a", "r", "t");
record(
  "env:empty-passed",
  same(envEmpty, [
    ["OPENBOT_AGENT_ID", "a"],
    ["OPENBOT_ROUTINE_ID", "r"],
    ["OPENBOT_ROUTINE_SCHEDULED_FOR", "t"],
  ]),
  envEmpty !== undefined,
);

async function wiredRun(disabled: boolean, scriptBody: string): Promise<string> {
  if (disabled) process.env.OPENBOT_ROUTINE_CHECK_SCRIPT_DISABLED = "1";
  else delete process.env.OPENBOT_ROUTINE_CHECK_SCRIPT_DISABLED;
  const root = await mkdtemp(join(tmpdir(), "openbot-routine-check-native-"));
  const scriptsDir = join(root, ROUTINE_CHECK_SCRIPT_FOLDER);
  mkdirSync(scriptsDir, { recursive: true });
  const scriptPath = join(scriptsDir, "check.sh");
  writeFileSync(scriptPath, `#!/bin/sh\n${scriptBody}\n`);
  chmodSync(scriptPath, 0o755);
  const run: RoutineCheckScriptRun = {
    agent: {
      id: "agent-1",
      access: undefined,
      additionalFolders: [],
      excludedFolders: [],
      workspacePath: root,
    },
    sharedRoot: root,
    checkScript: "check.sh",
    routineId: "routine-1",
    scheduledFor: "2026-01-01T00:00:00.000Z",
  };
  return Effect.runPromise(runRoutineCheckScript(run));
}

const wiredCases: Array<{ name: string; body: string; expected: string }> = [
  { name: "script-says-skip", body: `echo '{"wakeAgent":false}'`, expected: "skip" },
  { name: "script-says-wake", body: `echo '{"wakeAgent":true}'`, expected: "wake" },
  { name: "script-plain", body: `echo done`, expected: "wake" },
];

for (const entry of wiredCases) {
  const expected = await wiredRun(true, entry.body);
  const actual = await wiredRun(false, entry.body);
  record(`wired:${entry.name}`, actual === expected && actual === entry.expected, true);
}

const nonascii = routineCheckScriptSaysSkipNative('{"wakeAgent":false,"note":"café"}\n');
record("skip:nonascii", nonascii === true, true);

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
  throw new Error(`${report.failed} routine check script case(s) differ. See ${join(outDir, "report.json")}`);
}
