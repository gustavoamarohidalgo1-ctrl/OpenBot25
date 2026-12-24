import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const { pumpDecisionNative } = nativeInlineAdapter(
  "agent-data/agent-database-supervisor",
  "openbot_native_agent_database_supervisor_v1",
  "OPENBOT_AGENT_DATABASE_SUPERVISOR_DISABLED",
).api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-seventyfour-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "pump-timed-out",
  pumpDecisionNative({
    guardBlocked: false,
    waitingToRetry: false,
    hostReady: true,
    nextPresent: true,
    timedOut: true,
  }),
  { code: "timedOut" },
);

push(
  results,
  "recent-errors-text",
  bridgeValue({
    op: "toolRouterFlow.w",
    errors: [
      { at: 2, formattedText: "b" },
      { at: 1, formattedText: "a" },
      { at: 3, formattedText: "b" },
    ],
    keepLast: 5,
    charLimit: 100,
  }),
  "a\nb",
);

push(
  results,
  "listed-description",
  bridgeValue({
    op: "toolRouterFlow.A",
    channels: ["x".repeat(300), "x".repeat(301), `${"á".repeat(298)} ${"b".repeat(10)}`].map((instructions, id) => ({
      id,
      instructions,
    })),
    limit: 300,
  }),
  {
    channels: [
      { id: 0, instructions: "x".repeat(300) },
      { id: 1, instructions: `${"x".repeat(299)}…` },
      { id: 2, instructions: `${"á".repeat(298)}…` },
    ],
  },
);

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
  throw new Error(`${report.failed} misc sweep seventyfour case(s) differ. See ${join(outDir, "report.json")}`);
}
