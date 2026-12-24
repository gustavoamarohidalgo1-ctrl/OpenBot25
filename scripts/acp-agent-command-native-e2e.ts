import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { agentCommandForm, assertAgentArgs, assertWindowsScriptArgs } from "../src/backend/acp-agent-command";
import { nativeInlineAdapter } from "../src/backend/native-request";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "acp-agent-command-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const {
  agentArgsValidNative,
  agentCommandFormNative,
  windowsScriptValidNative,
} = nativeInlineAdapter("acp-agent-command", "openbot_native_acp_agent_command_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "acp-agent-command-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

results.push({
  name: "ascii-command-and-unicode-fallback",
  pass:
    agentCommandFormNative("tool", false, false) === "name" &&
    agentCommandFormNative("café", false, false) === null,
});

function attempt(run: () => unknown): string {
  try {
    return JSON.stringify(run()) ?? "undefined";
  } catch (error) {
    return `threw:${error instanceof Error ? error.name : String(error)}`;
  }
}

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: matchesRecord(name, attempt(run)) });
}

const formCases: Array<{ readonly command: string; readonly platform: NodeJS.Platform }> = [
  { command: "", platform: "darwin" },
  { command: "x".repeat(1025), platform: "darwin" },
  { command: "agent", platform: "darwin" },
  { command: "a".repeat(128), platform: "darwin" },
  { command: "a".repeat(129), platform: "darwin" },
  { command: "-agent", platform: "darwin" },
  { command: "~/bin/agent", platform: "darwin" },
  { command: "~", platform: "darwin" },
  { command: "agent --flag", platform: "linux" },
  { command: " agent", platform: "linux" },
  { command: "agent ", platform: "linux" },
  { command: "agent\n", platform: "linux" },
  { command: "/usr/bin/agent", platform: "darwin" },
  { command: "C:\\tools\\agent.exe", platform: "win32" },
  { command: "C:\\tools\\agent.exe", platform: "darwin" },
  { command: "C:/tools/agent", platform: "win32" },
  { command: "agent.exe", platform: "win32" },
  { command: "a+b_c.d-e", platform: "linux" },
  { command: "agent!", platform: "linux" },
  { command: "café", platform: "linux" },
  { command: "./agent", platform: "linux" },
  { command: "agent\0x", platform: "linux" },
];
for (const [index, entry] of formCases.entries()) {
  compare(`command-form-${index}`, () => agentCommandForm(entry.command, entry.platform));
}

const argsCases: Array<{ readonly args: readonly string[] }> = [
  { args: [] },
  { args: ["--flag", "value"] },
  { args: Array.from({ length: 33 }, () => "x") },
  { args: Array.from({ length: 32 }, () => "x") },
  { args: ["x".repeat(1025)] },
  { args: ["x".repeat(1024)] },
  { args: ["bad\narg"] },
  { args: [""] },
];
for (const [index, entry] of argsCases.entries()) {
  compare(`assert-args-${index}`, () => assertAgentArgs(entry.args));
}

const windowsCases: Array<{
  readonly executable: string;
  readonly args: readonly string[];
  readonly platform: NodeJS.Platform;
}> = [
  { executable: "x.cmd", args: ["--flag", "a/b"], platform: "win32" },
  { executable: "x.cmd", args: ["a b"], platform: "win32" },
  { executable: "x.bat", args: ['a"b'], platform: "win32" },
  { executable: 'x".cmd', args: ["ok"], platform: "win32" },
  { executable: "x.cmd", args: ["a b"], platform: "darwin" },
  { executable: "x.exe", args: ["a b"], platform: "win32" },
  { executable: "x.CMD", args: [""], platform: "win32" },
  { executable: "x.cmd", args: ["a\\b", "c:d=e@f+g,h.i_j-k"], platform: "win32" },
];
for (const [index, entry] of windowsCases.entries()) {
  compare(`windows-script-${index}`, () => assertWindowsScriptArgs(entry.executable, entry.args, entry.platform));
}

results.push({
  name: "direct-form",
  pass:
    agentCommandFormNative("agent", false, false) === "name" &&
    agentCommandFormNative("~/bin/agent", false, false) === "home" &&
    agentCommandFormNative("/usr/bin/agent", false, true) === "path" &&
    agentCommandFormNative("bad!", false, false) === null,
});
results.push({
  name: "direct-args",
  pass:
    agentArgsValidNative(["--flag"]) === true &&
    agentArgsValidNative(["bad arg\n"]) === false &&
    windowsScriptValidNative({ executable: "x.cmd", args: ["a b"], applicable: true }) === false &&
    windowsScriptValidNative({ executable: "x.cmd", args: ["a b"], applicable: false }) === true,
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} acp-agent-command case(s) differ. See ${join(outDir, "report.json")}`);
}
