import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { isTerminalTtyNative, terminalLoginCommandNative } = nativeAdapter("provider-terminal-login").api;

function terminalLoginCommand(executable: string): string {
  return terminalLoginCommandNative(executable) ?? `'${executable.replaceAll("'", "'\\''")}'`;
}
function isTerminalTty(tty: string): boolean {
  return isTerminalTtyNative(tty) ?? /^\/dev\/ttys\d+$/u.test(tty);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-terminal-login-native-e2e");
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
    name: "command-plain",
    run: () => terminalLoginCommand("/usr/bin/codex"),
    native: () => terminalLoginCommandNative("/usr/bin/codex"),
    expected: "'/usr/bin/codex'",
  },
  {
    name: "command-quote",
    run: () => terminalLoginCommand("/opt/a'b/run"),
    native: () => terminalLoginCommandNative("/opt/a'b/run"),
    expected: "'/opt/a'\\''b/run'",
  },
  {
    name: "command-spaces",
    run: () => terminalLoginCommand("/opt/my cli/run --flag"),
    native: () => terminalLoginCommandNative("/opt/my cli/run --flag"),
    expected: "'/opt/my cli/run --flag'",
  },
  {
    name: "command-spanish-home",
    run: () => terminalLoginCommand("/Users/José/Mis programas “año” 😀/codex"),
    native: () => terminalLoginCommandNative("/Users/José/Mis programas “año” 😀/codex"),
    expected: "'/Users/José/Mis programas “año” 😀/codex'",
  },
  {
    name: "tty-valid",
    run: () => isTerminalTty("/dev/ttys012"),
    native: () => isTerminalTtyNative("/dev/ttys012"),
    expected: true,
  },
  {
    name: "tty-empty-suffix",
    run: () => isTerminalTty("/dev/ttys"),
    native: () => isTerminalTtyNative("/dev/ttys"),
    expected: false,
  },
  {
    name: "tty-other-device",
    run: () => isTerminalTty("/dev/tty1"),
    native: () => isTerminalTtyNative("/dev/tty1"),
    expected: false,
  },
  {
    name: "tty-trailing-text",
    run: () => isTerminalTty("/dev/ttys12x"),
    native: () => isTerminalTtyNative("/dev/ttys12x"),
    expected: false,
  },
  {
    name: "tty-other-digits",
    run: () => isTerminalTty("/dev/ttys١٢"),
    native: () => isTerminalTtyNative("/dev/ttys١٢"),
    expected: false,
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
    `${report.failed} provider-terminal-login-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
