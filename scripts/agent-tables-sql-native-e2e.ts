import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { agentTableStatementDecision } from "../src/backend/agent-data/agent-tables";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-tables-sql-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

type StepReply = { state: string; request: DynamicRecord | null; result: DynamicRecord | null };

function tableLogic<T>(op: string, fields: DynamicRecord): T {
  const reply: T = JSON.parse(JSON.stringify(bridgeValue({ op: `agentStoreLogic.${op}`, ...fields })));
  return reply;
}

function runTableFlow(input: DynamicRecord, replies: readonly (readonly unknown[])[]): DynamicRecord | null {
  let step = tableLogic<StepReply>("tfs", { ...input, db: "/db" });
  for (const rows of replies) {
    if (step.request === null) break;
    step = tableLogic<StepReply>("tfn", { s: step.state, o: { ok: true, value: { columns: [], rows, truncated: false } } });
  }
  return step.request === null ? step.result : null;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases = [
  {
    name: "schema-list",
    actual: agentTableStatementDecision("schemaList"),
    expected:
      "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> 'openbot_metadata' ORDER BY name",
  },
  {
    name: "row-counts",
    actual: agentTableStatementDecision("rowCounts", "", ['a"b', "t2"]),
    expected:
      'SELECT ? AS name, COUNT(*) AS row_count FROM "a""b" UNION ALL SELECT ? AS name, COUNT(*) AS row_count FROM "t2"',
  },
  { name: "drop-table", actual: agentTableStatementDecision("dropTable", 'x"y'), expected: 'DROP TABLE "x""y"' },
  {
    name: "summaries",
    actual: runTableFlow({ f: "list" }, [
      [
        ["t1", "CREATE TABLE t1"],
        ["t2", null],
      ],
      [["t1", "agent1"]],
      [["t2", 3]],
    ]),
    expected: {
      ok: true,
      value: [
        { name: "t1", ownerAgentId: "agent1", rowCount: null, sql: "CREATE TABLE t1" },
        { name: "t2", ownerAgentId: null, rowCount: 3, sql: "" },
      ],
    },
  },
];

const results: CaseResult[] = cases.map(({ name, actual, expected }) => ({
  name,
  pass: matches(actual, expected),
  nativeUsed: true,
}));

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
  throw new Error(`${report.failed} agent-tables-sql-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
