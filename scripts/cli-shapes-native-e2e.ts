import { mkdirSync, writeFileSync } from "node:fs";
import { extname, join } from "node:path";
import {
  NATIVE_VERSION_PARSERS,
  antigravityHasUsageCommand,
  antigravityReportsUsage,
  antigravityTakesStateFolders,
  claudeTakesPromptSnapshotFlag,
  cliSpawnTarget,
  codexTakesDynamicSubagentTools,
  codexTakesMcpToolListChanged,
  configuredCliPath,
  isWindowsRunnable,
  parseBunVersion,
  parseClaudeVersion,
  parseClineVersion,
  parseCodexVersion,
  parseCursorManifestVersion,
  parseGrokVersion,
  parseKimiVersion,
  parseOpencodeVersion,
  windowsPathExtensions,
} from "../src/backend/cli";
import { nativeInlineAdapter } from "../src/backend/native-request";

const callNativeObject = nativeInlineAdapter("cli-shapes", "openbot_native_cli_shapes_v1");

const cliShapesNativeOperations = callNativeObject.api;

function configuredCliPathNative(provider: string): string | null | undefined { const envValue = process.env[`OPENBOT_${provider.toUpperCase()}_PATH`] ?? null; return callNativeObject.select("nullableText", { op: "configuredPath", envValue }); }

const cliShapesOps = cliShapesNativeOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "cli-shapes-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function attempt(run: () => unknown): string {
  try {
    return JSON.stringify(run()) ?? "undefined";
  } catch (error) {
    return `threw:${error instanceof Error ? error.name : String(error)}`;
  }
}

const EXPECTED: Readonly<Record<string, unknown>> = {
  "codex-version-0": "\"0.162.0\"",
  "codex-version-1": "\"0.162.0\"",
  "codex-version-2": "\"0.156.0\"",
  "codex-version-3": "threw:CodexCliError",
  "codex-version-4": "\"2.3.4\"",
  "codex-version-5": "\"1.0.0\"",
  "codex-version-6": "\"1.2.3\"",
  "codex-version-7": "\"1.2.3\"",
  "codex-version-8": "threw:CodexCliError",
  "codex-version-9": "\"1.2.3\"",
  "codex-version-10": "\"1.2.3\"",
  "claude-version-0": "\"2.1.263\"",
  "claude-version-1": "\"10.20.30\"",
  "claude-version-2": "\"2.1.263\"",
  "claude-version-3": "threw:CodexCliError",
  "claude-version-4": "threw:CodexCliError",
  "claude-version-5": "\"1.2.3\"",
  "grok-version-0": "\"1.0.5\"",
  "grok-version-1": "\"2.0.0\"",
  "grok-version-2": "\"3.4.5\"",
  "grok-version-3": "\"9.9.9\"",
  "grok-version-4": "threw:CodexCliError",
  "grok-version-5": "\"4.5.6\"",
  "opencode-version-0": "\"1.2.3\"",
  "opencode-version-1": "\"1.2.3\"",
  "opencode-version-2": "\"1.2.3\"",
  "opencode-version-3": "\"1.2.3\"",
  "opencode-version-4": "\"1.2.3\"",
  "opencode-version-5": "threw:CodexCliError",
  "opencode-version-6": "threw:CodexCliError",
  "opencode-version-7": "threw:CodexCliError",
  "opencode-version-8": "\"2.0.0\"",
  "opencode-version-9": "threw:CodexCliError",
  "cline-version-0": "\"3.0.68\"",
  "cline-version-1": "\"3.0.68\"",
  "cline-version-2": "threw:CodexCliError",
  "cline-version-3": "threw:CodexCliError",
  "kimi-version-0": "\"1.52.0\"",
  "kimi-version-1": "\"1.52.0\"",
  "kimi-version-2": "\"1.52.0\"",
  "kimi-version-3": "\"1.52.0\"",
  "kimi-version-4": "threw:CodexCliError",
  "kimi-version-5": "\"2.0.0\"",
  "kimi-version-6": "\"1.52.0\"",
  "bun-version-0": "\"1.21.0\"",
  "bun-version-1": "\"1.21.0\"",
  "bun-version-2": "threw:CodexCliError",
  "bun-version-3": "threw:CodexCliError",
  "bun-version-4": "\"1.21.0\"",
  "bun-version-5": "\"1.21.0\"",
  "claude-gate-0": "true",
  "codex-dynamic-gate-0": "true",
  "codex-mcp-gate-0": "true",
  "antigravity-folders-gate-0": "true",
  "antigravity-usage-gate-0": "true",
  "antigravity-command-gate-0": "true",
  "claude-gate-1": "false",
  "codex-dynamic-gate-1": "true",
  "codex-mcp-gate-1": "true",
  "antigravity-folders-gate-1": "true",
  "antigravity-usage-gate-1": "true",
  "antigravity-command-gate-1": "true",
  "claude-gate-2": "true",
  "codex-dynamic-gate-2": "true",
  "codex-mcp-gate-2": "true",
  "antigravity-folders-gate-2": "true",
  "antigravity-usage-gate-2": "true",
  "antigravity-command-gate-2": "true",
  "claude-gate-3": "false",
  "codex-dynamic-gate-3": "true",
  "codex-mcp-gate-3": "false",
  "antigravity-folders-gate-3": "false",
  "antigravity-usage-gate-3": "false",
  "antigravity-command-gate-3": "false",
  "claude-gate-4": "false",
  "codex-dynamic-gate-4": "false",
  "codex-mcp-gate-4": "false",
  "antigravity-folders-gate-4": "false",
  "antigravity-usage-gate-4": "false",
  "antigravity-command-gate-4": "false",
  "claude-gate-5": "false",
  "codex-dynamic-gate-5": "true",
  "codex-mcp-gate-5": "true",
  "antigravity-folders-gate-5": "false",
  "antigravity-usage-gate-5": "false",
  "antigravity-command-gate-5": "false",
  "claude-gate-6": "false",
  "codex-dynamic-gate-6": "true",
  "codex-mcp-gate-6": "true",
  "antigravity-folders-gate-6": "true",
  "antigravity-usage-gate-6": "false",
  "antigravity-command-gate-6": "false",
  "claude-gate-7": "false",
  "codex-dynamic-gate-7": "true",
  "codex-mcp-gate-7": "true",
  "antigravity-folders-gate-7": "true",
  "antigravity-usage-gate-7": "true",
  "antigravity-command-gate-7": "false",
  "claude-gate-8": "false",
  "codex-dynamic-gate-8": "true",
  "codex-mcp-gate-8": "true",
  "antigravity-folders-gate-8": "true",
  "antigravity-usage-gate-8": "true",
  "antigravity-command-gate-8": "true",
  "claude-gate-9": "true",
  "codex-dynamic-gate-9": "true",
  "codex-mcp-gate-9": "true",
  "antigravity-folders-gate-9": "true",
  "antigravity-usage-gate-9": "true",
  "antigravity-command-gate-9": "true",
  "configured-path-0": "\"/opt/codex/bin\"",
  "configured-path-1": "null",
  "configured-path-2": "null",
  "configured-path-3": "null",
  "configured-path-4": "\"/opt/codex\"",
  "spawn-plain": "{\"command\":\"/usr/bin/x\",\"args\":[\"a b\"],\"windowsVerbatimArguments\":false}",
  "spawn-cmd": "{\"command\":\"cmd.exe\",\"args\":[\"/d\",\"/s\",\"/c\",\"\\\"\\\"C:\\\\tools\\\\x.cmd\\\" \\\"a b\\\" \\\"100%%cd:~,%\\\" plain\\\"\"],\"windowsVerbatimArguments\":true}",
  "spawn-bat": "{\"command\":\"cmd.exe\",\"args\":[\"/d\",\"/s\",\"/c\",\"\\\"\\\"x.bat\\\" \\\"a\\\\b c\\\" \\\"say \\\"\\\"hi\\\"\\\"\\\" \\\"%%cd:~,%PATH%%cd:~,%\\\" \\\"\\\"\\\"\"],\"windowsVerbatimArguments\":true}",
  "antigravity-version-0": "\"1.2.3\"",
  "antigravity-version-1": "\"1.2.3\"",
  "antigravity-version-2": "threw:CodexCliError",
  "antigravity-version-3": "\"01.2.3\"",
  "antigravity-version-4": "threw:CodexCliError",
  "antigravity-version-5": "threw:CodexCliError",
  "antigravity-version-6": "threw:CodexCliError",
  "antigravity-version-7": "threw:CodexCliError",
  "antigravity-version-8": "\"10.20.30\"",
  "pi-version-0": "\"1.2.3\"",
  "pi-version-1": "\"1.2.3\"",
  "pi-version-2": "\"1.2.3\"",
  "pi-version-3": "\"1.2.3\"",
  "pi-version-4": "threw:CodexCliError",
  "pi-version-5": "threw:CodexCliError",
  "pi-version-6": "threw:CodexCliError",
  "pi-version-7": "threw:CodexCliError",
  "pi-version-8": "\"2.0.0\"",
  "pi-version-9": "\"3.4.5\"",
  "pi-version-10": "threw:CodexCliError",
  "muse-version-0": "\"1.2.3-R4\"",
  "muse-version-1": "\"1.2.3-R4.5\"",
  "muse-version-2": "threw:CodexCliError",
  "muse-version-3": "threw:CodexCliError",
  "muse-version-4": "\"1.2.3-R4.5\"",
  "muse-version-5": "\"1.2.3\"",
  "muse-version-6": "\"1.2.3\"",
  "muse-version-7": "\"9.9.9\"",
  "muse-version-8": "\"1.2.3\"",
  "muse-version-9": "\"2.0.0-R10\"",
  "devin-version-0": "\"1.2.3\"",
  "devin-version-1": "\"1.2.3\"",
  "devin-version-2": "\"1.2.3\"",
  "devin-version-3": "\"1.2.3\"",
  "devin-version-4": "\"1.2.3\"",
  "devin-version-5": "threw:CodexCliError",
  "devin-version-6": "\"9.9.9\"",
  "copilot-version-0": "\"1.2.3\"",
  "copilot-version-1": "\"2.0.0\"",
  "copilot-version-2": "\"1.2.3\"",
  "copilot-version-3": "threw:CodexCliError",
  "copilot-version-4": "\"1.2.3\"",
  "mistral-version-0": "\"0.1.0\"",
  "mistral-version-1": "\"0.1.0\"",
  "mistral-version-2": "threw:CodexCliError",
  "mistral-version-3": "\"0.1.0\"",
  "cursor-manifest-0": "\"2026.09.28-64d2043\"",
  "cursor-manifest-1": "\"2026.09.28-64d2043\"",
  "cursor-manifest-2": "\"2026.09.28-12-34-56-abcdef1\"",
  "cursor-manifest-3": "threw:CodexCliError",
  "cursor-manifest-4": "threw:CodexCliError",
  "cursor-manifest-5": "threw:CodexCliError",
  "cursor-manifest-6": "threw:CodexCliError",
  "cursor-manifest-7": "threw:CodexCliError",
  "cursor-manifest-8": "threw:CodexCliError",
  "cursor-manifest-9": "threw:CodexCliError",
  "cursor-manifest-10": "threw:CodexCliError",
  "cursor-manifest-11": "threw:CodexCliError",
  "windows-extensions-0": "[\".com\",\".exe\",\".bat\",\".cmd\"]",
  "windows-extensions-1": "[\".com\",\".exe\",\".bat\",\".cmd\"]",
  "windows-extensions-2": "[\".exe\",\".bat\"]",
  "windows-extensions-3": "[\".exe\",\".cmd\"]",
  "windows-extensions-4": "[]",
  "windows-extensions-5": "[\".exe\",\".exe\",\".exe\"]",
  "windows-runnable-0": "true",
  "windows-runnable-1": "true",
  "windows-runnable-2": "false",
  "windows-runnable-3": "true",
  "windows-runnable-4": "false",
  "windows-runnable-5": "true",
  "windows-runnable-6": "true",
  "windows-runnable-7": "true",
  "spawn-cmd-empty": "{\"command\":\"cmd.exe\",\"args\":[\"/d\",\"/s\",\"/c\",\"\\\"\\\"x.cmd\\\"\\\"\"],\"windowsVerbatimArguments\":true}",
  "spawn-sh-plain": "{\"command\":\"/usr/bin/tool.sh\",\"args\":[\"a\"],\"windowsVerbatimArguments\":false}",
  "spawn-cmd-upper": "{\"command\":\"cmd.exe\",\"args\":[\"/d\",\"/s\",\"/c\",\"\\\"\\\"TOOL.CMD\\\" \\\"a b\\\"\\\"\"],\"windowsVerbatimArguments\":true}",
  "spawn-bat-percent": "{\"command\":\"cmd.exe\",\"args\":[\"/d\",\"/s\",\"/c\",\"\\\"\\\"C:\\\\tools\\\\100%%.bat\\\" \\\"%%cd:~,%PATH%%cd:~,%\\\" \\\"say \\\"\\\"hi\\\"\\\"\\\" trailing\\\\\\\"\"],\"windowsVerbatimArguments\":true}",
  "spawn-darwin-plain": "{\"command\":\"x.cmd\",\"args\":[\"a\"],\"windowsVerbatimArguments\":false}",
};

function compare(name: string, run: () => unknown): void {
  const pass = name in EXPECTED && JSON.stringify(attempt(run)) === JSON.stringify(EXPECTED[name]);
  results.push({ name, pass });
}

const codexCases: readonly string[] = [
  "codex-cli 0.162.0",
  "codex-cli v0.162.0",
  "0.156.0",
  "codex-cli 1.2",
  "garbage 2.3.4-alpha",
  "CODEX-CLI\t1.0.0",
  "x1.2.3.4",
  "v1.2.3",
  "",
  "01.002.0003",
  "codex-cli1.2.3",
];
for (const [index, output] of codexCases.entries()) {
  compare(`codex-version-${index}`, () => parseCodexVersion(output));
}

const claudeCases: readonly string[] = [
  "2.1.263 (Claude Code)",
  "prefix 10.20.30 suffix",
  "v2.1.263",
  "2.1",
  "",
  "1.2.3.4",
];
for (const [index, output] of claudeCases.entries()) {
  compare(`claude-version-${index}`, () => parseClaudeVersion(output));
}

const grokCases: readonly string[] = [
  "grok-cli v1.0.5",
  "grok 2.0.0",
  "v3.4.5",
  "9.9.9",
  "grok-cli v1.2",
  "GROK-CLI 4.5.6",
];
for (const [index, output] of grokCases.entries()) {
  compare(`grok-version-${index}`, () => parseGrokVersion(output));
}

const opencodeCases: readonly string[] = [
  "opencode 1.2.3",
  "1.2.3-beta.1",
  "v1.2.3+build.5",
  "opencode v1.2.3",
  " opencode 1.2.3 ",
  "opencode 1.2.3 extra",
  "x opencode 1.2.3",
  "opencode1.2.3",
  "OPENCODE V2.0.0",
  "1.2.3-",
];
for (const [index, output] of opencodeCases.entries()) {
  compare(`opencode-version-${index}`, () => parseOpencodeVersion(output));
}

const clineCases: readonly string[] = ["cline 3.0.68", "v3.0.68-rc.1", "cline2.0.0", "cline 3.0.68 extra"];
for (const [index, output] of clineCases.entries()) {
  compare(`cline-version-${index}`, () => parseClineVersion(output));
}

const kimiCases: readonly string[] = [
  "kimi version 1.52.0",
  "kimi, version v1.52.0",
  "1.52.0.1",
  "kimi version 1.52.0-beta.2",
  "kimi 1.52.0",
  "KIMI, VERSION 2.0.0",
  "1.52.0+build",
];
for (const [index, output] of kimiCases.entries()) {
  compare(`kimi-version-${index}`, () => parseKimiVersion(output));
}

const bunCases: readonly string[] = ["1.21.0", "v1.21.0", "V1.21.0", "bun 1.21.0", " 1.21.0 ", "1.21.0-nightly.1"];
for (const [index, output] of bunCases.entries()) {
  compare(`bun-version-${index}`, () => parseBunVersion(output));
}

const gateCases: ReadonlyArray<{ readonly version: string }> = [
  { version: "2.1.263" },
  { version: "2.1.262" },
  { version: "2.1" },
  { version: "0.162.0" },
  { version: "0.161.9" },
  { version: "0.164.0" },
  { version: "1.5.3" },
  { version: "1.5.16" },
  { version: "1.5.22" },
  { version: "3.0.0" },
];
for (const [index, entry] of gateCases.entries()) {
  compare(`claude-gate-${index}`, () => claudeTakesPromptSnapshotFlag(entry.version));
  compare(`codex-dynamic-gate-${index}`, () => codexTakesDynamicSubagentTools(entry.version));
  compare(`codex-mcp-gate-${index}`, () => codexTakesMcpToolListChanged(entry.version));
  compare(`antigravity-folders-gate-${index}`, () => antigravityTakesStateFolders(entry.version));
  compare(`antigravity-usage-gate-${index}`, () => antigravityReportsUsage(entry.version));
  compare(`antigravity-command-gate-${index}`, () => antigravityHasUsageCommand(entry.version));
}

const savedCodexPath = process.env.OPENBOT_CODEX_PATH;
const configuredCases: ReadonlyArray<{ readonly value: string | undefined }> = [
  { value: "  /opt/codex/bin  " },
  { value: "" },
  { value: "   " },
  { value: undefined },
  { value: "/opt/codex" },
];
for (const [index, entry] of configuredCases.entries()) {
  compare(`configured-path-${index}`, () => {
    if (entry.value === undefined) {
      delete process.env.OPENBOT_CODEX_PATH;
    } else {
      process.env.OPENBOT_CODEX_PATH = entry.value;
    }
    return configuredCliPath("codex");
  });
}
if (savedCodexPath === undefined) {
  delete process.env.OPENBOT_CODEX_PATH;
} else {
  process.env.OPENBOT_CODEX_PATH = savedCodexPath;
}

compare("spawn-plain", () => cliSpawnTarget("/usr/bin/x", ["a b"], "win32"));
compare("spawn-cmd", () => cliSpawnTarget("C:\\tools\\x.cmd", ["a b", "100%", "plain"], "win32"));
compare("spawn-bat", () => cliSpawnTarget("x.bat", ["a\\b c", 'say "hi"', "%PATH%", ""], "win32"));

delete process.env.OPENBOT_CLI_SHAPES_DISABLED;

function batchOracle(argument: string): string {
  if (/^[\w\-.,/:=@+\\]+$/.test(argument)) return argument;
  let quoted = '"';
  let backslashes = 0;
  for (const character of argument) {
    if (character === "\\") {
      backslashes += 1;
    } else {
      if (character === '"') quoted += `${"\\".repeat(backslashes)}"`;
      backslashes = 0;
    }
    quoted += character === "%" ? "%%cd:~,%" : character;
  }
  return `${quoted}${"\\".repeat(backslashes)}"`;
}

process.env.OPENBOT_CLI_SHAPES_DISABLED = "1";

delete process.env.OPENBOT_CLI_SHAPES_DISABLED;

process.env.OPENBOT_CODEX_PATH = "  /opt/direct  ";
results.push({
  name: "direct-configured-path",
  pass: configuredCliPathNative("codex") === "/opt/direct",
});
if (savedCodexPath === undefined) {
  delete process.env.OPENBOT_CODEX_PATH;
} else {
  process.env.OPENBOT_CODEX_PATH = savedCodexPath;
}

const antigravityCases: readonly string[] = [
  "1.2.3",
  " 1.2.3 ",
  "v1.2.3",
  "01.2.3",
  "1.2.3.4",
  "",
  "1.2.3-beta",
  "1.2",
  "10.20.30",
];
for (const [index, output] of antigravityCases.entries()) {
  compare(`antigravity-version-${index}`, () => NATIVE_VERSION_PARSERS.antigravity(output));
}

const piCases: readonly string[] = [
  "pi 1.2.3",
  "1.2.3",
  "v1.2.3",
  "x 1.2.3-beta.1 y",
  "1.2.3.4",
  "a1.2.3",
  "pi v1.2.3+",
  "pi 1.2.3, next",
  " 2.0.0 ",
  "tool 3.4.5+b.2 done",
  "1.2.3-",
];
for (const [index, output] of piCases.entries()) {
  compare(`pi-version-${index}`, () => NATIVE_VERSION_PARSERS.pi(output));
}

const museCases: readonly string[] = [
  "1.2.3-R4",
  "1.2.3-R4.5",
  "x1.2.3",
  "v1.2.3",
  "release 1.2.3-R4.5.6",
  "(1.2.3)",
  "1.2.3-Rx",
  "9.9.9",
  "1.2.3-R4x",
  " 2.0.0-R10 ",
];
for (const [index, output] of museCases.entries()) {
  compare(`muse-version-${index}`, () => NATIVE_VERSION_PARSERS.muse(output));
}

const devinCases: readonly string[] = [
  "devin 1.2.3",
  "DEVIN\tv1.2.3",
  "devin 1.2.3-beta",
  "xdevin 1.2.3",
  "devin\n1.2.3",
  "devin1.2.3",
  "9.9.9",
];
for (const [index, output] of devinCases.entries()) {
  compare(`devin-version-${index}`, () => NATIVE_VERSION_PARSERS.devin(output));
}

const copilotCases: readonly string[] = [
  "Copilot CLI 1.2.3",
  "copilot cli v2.0.0",
  "Copilot  CLI 1.2.3",
  "Copilot CLI1.2.3",
  "1.2.3",
];
for (const [index, output] of copilotCases.entries()) {
  compare(`copilot-version-${index}`, () => NATIVE_VERSION_PARSERS.copilot(output));
}

const mistralCases: readonly string[] = ["vibe-acp 0.1.0", "VIBE-ACP v0.1.0", "vibe-acp0.1.0", "0.1.0"];
for (const [index, output] of mistralCases.entries()) {
  compare(`mistral-version-${index}`, () => NATIVE_VERSION_PARSERS.mistral(output));
}

const cursorManifests: readonly string[] = [
  '{"version":"2026.09.28-64d2043"}',
  '{"version":" 2026.09.28-64d2043 "}',
  '{"version":"2026.09.28-12-34-56-abcdef1"}',
  '{"version":"2026.9.28-64d2043"}',
  '{"version":"2026.09.28-64D2043"}',
  '{"version":"2026.09.28-64d204"}',
  '{"version":"2026.09.28-64d2043x"}',
  "not json",
  '["2026.09.28-64d2043"]',
  '{"version":123}',
  "{}",
  '{"version":"2026.09.28-12-34-56-ABCDEF1"}',
];
for (const [index, manifest] of cursorManifests.entries()) {
  compare(`cursor-manifest-${index}`, () => parseCursorManifestVersion(manifest));
}

delete process.env.OPENBOT_CLI_SHAPES_DISABLED;

const extensionCases: ReadonlyArray<{ readonly pathext: string | undefined }> = [
  { pathext: undefined },
  { pathext: "" },
  { pathext: ".EXE;.BAT" },
  { pathext: " .EXE ; ; .cmd " },
  { pathext: ";;;" },
  { pathext: ".EXE;.exe;.EXE" },
];
for (const [index, entry] of extensionCases.entries()) {
  compare(`windows-extensions-${index}`, () => windowsPathExtensions(entry.pathext));
}

const runnableCases: ReadonlyArray<{ readonly path: string; readonly pathext: string | undefined }> = [
  { path: "node.exe", pathext: ".EXE" },
  { path: "C:\\tools\\node.EXE", pathext: ".EXE" },
  { path: "node", pathext: ".EXE" },
  { path: "x.cmd", pathext: undefined },
  { path: "dir.x/node", pathext: ".EXE" },
  { path: ".exe", pathext: undefined },
  { path: "a.b/c.exe", pathext: ".EXE" },
  { path: "x.bat", pathext: ".EXE;.BAT" },
];
for (const [index, entry] of runnableCases.entries()) {
  compare(`windows-runnable-${index}`, () => isWindowsRunnable(entry.path, entry.pathext));
}


process.env.OPENBOT_CLI_SHAPES_DISABLED = "1";

delete process.env.OPENBOT_CLI_SHAPES_DISABLED;

compare("spawn-cmd-empty", () => cliSpawnTarget("x.cmd", [], "win32"));
compare("spawn-sh-plain", () => cliSpawnTarget("/usr/bin/tool.sh", ["a"], "win32"));
compare("spawn-cmd-upper", () => cliSpawnTarget("TOOL.CMD", ["a b"], "win32"));
compare("spawn-bat-percent", () =>
  cliSpawnTarget("C:\\tools\\100%.bat", ["%PATH%", 'say "hi"', "trailing\\"], "win32"),
);
compare("spawn-darwin-plain", () => cliSpawnTarget("x.cmd", ["a"], "darwin"));

delete process.env.OPENBOT_CLI_SHAPES_DISABLED;

function spawnOracle(
  executable: string,
  argv: readonly string[],
  platform: string,
): { command: string; args: string[]; windowsVerbatimArguments: boolean } {
  const launcher = platform === "win32" && [".bat", ".cmd"].includes(extname(executable).toLowerCase());
  if (!launcher) {
    return { command: executable, args: [...argv], windowsVerbatimArguments: false };
  }
  const commandLine = [`"${executable.replaceAll("%", "%%")}"`, ...argv.map(batchOracle)].join(" ");
  return {
    command: process.env.ComSpec?.trim() || "cmd.exe",
    args: ["/d", "/s", "/c", `"${commandLine}"`],
    windowsVerbatimArguments: true,
  };
}

const spawnCases: Array<{ readonly executable: string; readonly argv: readonly string[]; readonly platform: string }> =
  [
    { executable: "x.cmd", argv: [], platform: "win32" },
    { executable: "/usr/bin/tool.sh", argv: ["a"], platform: "win32" },
    { executable: "TOOL.CMD", argv: ["a b"], platform: "win32" },
    { executable: "C:\\tools\\100%.bat", argv: ["%PATH%", 'say "hi"', "trailing\\"], platform: "win32" },
    { executable: "x.cmd", argv: ["a"], platform: "darwin" },
    { executable: "x.ps1", argv: ["a"], platform: "win32" },
  ];
for (const [index, entry] of spawnCases.entries()) {
  const native = cliShapesOps.spawnTargetNative({
    executable: entry.executable,
    argv: entry.argv,
    launcher: entry.platform === "win32" && [".bat", ".cmd"].includes(extname(entry.executable).toLowerCase()),
    comspec: process.env.ComSpec?.trim() || "cmd.exe",
  });
  results.push({
    name: `spawn-target-${index}`,
    pass:
      native !== undefined &&
      JSON.stringify(native) === JSON.stringify(spawnOracle(entry.executable, entry.argv, entry.platform)),
  });
}

process.env.OPENBOT_CLI_SHAPES_DISABLED = "1";

delete process.env.OPENBOT_CLI_SHAPES_DISABLED;

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} cli-shapes case(s) differ. See ${join(outDir, "report.json")}`);
}
