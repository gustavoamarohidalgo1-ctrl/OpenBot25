import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter, nativeDocument, nativeInlineAdapter, nativeStringFilter } from "../src/backend/native-request";

const schemaFilter = nativeStringFilter("openbot_native_database_schema_v1");
const databaseSchema = (request: object) =>
  nativeDocument<{ value: unknown }>("object", schemaFilter(JSON.stringify(request)))?.value;

const channelStoreOps = nativeInlineAdapter("channel-store", "openbot_native_channel_store_v1").api;

const { readTableNamesNative } = harnessOperations;

const callNative = nativeAdapter("conversation-snapshots");

function isClaudeNarrationNative(fields: NativeRecord<"IsClaudeNarrationInput">): boolean | undefined {
  const result = callNative({ op: "isClaudeNarration", ...fields });
  return result?.value === "true" ? true : result?.value === "false" ? false : undefined;
}

const workflowAnswersOps = nativeAdapter("workflows/workflow-answers").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fourteen-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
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
  "run-input-problems-missing",
  parsed(
    workflowAnswersOps.runInputProblemsNative({
      fieldsEmpty: false,
      recordPresent: false,
      fieldsJoined: "color, size",
      problems: [],
    }),
  ),
  [{ name: "color, size", problem: "json" }],
);
push(
  results,
  "run-input-problems-ok",
  parsed(
    workflowAnswersOps.runInputProblemsNative({
      fieldsEmpty: false,
      recordPresent: true,
      fieldsJoined: "color",
      problems: [],
    }),
  ),
  [],
);

push(results, "parsed-json-column-value", channelStoreOps.parsedJsonColumnNative(true, true), "value");
push(results, "parsed-json-column-fallback", channelStoreOps.parsedJsonColumnNative(false, false), "fallback");
push(
  results,
  "is-claude-narration",
  isClaudeNarrationNative({ author: "assistant", itemType: "commentary", hasTurnId: true, isReasoning: false }),
  true,
);
push(
  results,
  "is-claude-narration-reasoning",
  isClaudeNarrationNative({ author: "assistant", itemType: "commentary", hasTurnId: true, isReasoning: true }),
  false,
);
push(
  results,
  "fk-violations",
  databaseSchema({
    op: "readForeignKeyViolations",
    rows: [
      { table: "child", parent: "parent" },
      { table: "child", parent: "parent" },
      { table: "grandchild", parent: "child" },
    ],
  }),
  [
    ["child -> parent", 2],
    ["grandchild -> child", 1],
  ],
);
push(results, "quick-check-ok", databaseSchema({ op: "assertQuickCheck", problems: ["ok"], errorText: "DB FAILED" }), "ok");
push(results, "quick-check-bad", databaseSchema({ op: "assertQuickCheck", problems: ["row 5 missing"], errorText: "DB FAILED" }), "error:DB FAILED");
push(results, "read-table-names", parsed(readTableNamesNative([{ name: "users" }, { name: "orders" }])), [
  "users",
  "orders",
]);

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
  throw new Error(`${report.failed} misc sweep fourteen case(s) differ. See ${join(outDir, "report.json")}`);
}
