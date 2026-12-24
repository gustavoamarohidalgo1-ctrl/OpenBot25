import { nativeAdapter } from "../src/backend/native-request";
import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openBotToolFailure } from "../src/backend/agent/routine-tools";

const callNative = nativeAdapter("agent/routine-tool-result");
const { openBotToolFailureTextNative } = callNative.api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-tool-result-native-e2e");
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
  process.env.OPENBOT_ROUTINE_TOOL_RESULT_DISABLED = "1";
  try {
    return run();
  } finally {
    delete process.env.OPENBOT_ROUTINE_TOOL_RESULT_DISABLED;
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

function failure(message: string, details?: Readonly<Record<string, number>>) {
  return openBotToolFailure(message, details).contentItems[0]?.text;
}

const cases: Case[] = [
  {
    name: "plain-failure",
    run: () => failure("boom"),
    native: () => openBotToolFailureTextNative("boom", []),
  },
  {
    name: "failure-with-details",
    run: () => failure("bad", { count: 2, total: 5 }),
    native: () =>
      openBotToolFailureTextNative("bad", [
        ["count", 2],
        ["total", 5],
      ]),
  },
  {
    name: "failure-quoted-message",
    run: () => failure('say "hi"\nbye'),
    native: () => openBotToolFailureTextNative('say "hi"\nbye', []),
  },
  {
    name: "failure-accents",
    run: () => failure("No se encontró “canción” 👍\u2028", { año: 1.5 }),
    native: () => openBotToolFailureTextNative("No se encontró “canción” 👍\u2028", [["año", 1.5]]),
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
  throw new Error(`${report.failed} routine-tool-result case(s) differ. See ${join(outDir, "report.json")}`);
}
