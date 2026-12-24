import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { cellValue } from "../src/backend/agent-data/agent-database-host";

import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter, nativeDocument, nativeStringFilter } from "../src/backend/native-request";
import { newAnswerProblemsNative } from "../src/backend/workflows/workflow-layout-native";

const schemaFilter = nativeStringFilter("openbot_native_database_schema_v1");
const databaseSchema = (request: object) =>
  nativeDocument<{ value: unknown }>("object", schemaFilter(JSON.stringify(request)))?.value;

const callNative = nativeAdapter("workflows/workflow-layout");

function stringValue(request: unknown): string | undefined {
  return callNative.select("text", request);
}
function checkMediaNative(fields: NativeRecord<"CheckMediaInput">): string | null | undefined {
  const { op: stepOp, ...rest } = fields;
  const text = stringValue({ op: "checkMedia", opIndex: stepOp, ...rest });
  if (text === undefined) return undefined;
  return text === "null" ? null : text;
}

function checkAgentStepModelNative(fields: NativeRecord<"CheckAgentStepModelInput">): string | null | undefined {
  const { op: stepOp, ...rest } = fields;
  const text = stringValue({ op: "checkAgentStepModel", opIndex: stepOp, ...rest });
  if (text === undefined) return undefined;
  return text === "null" ? null : text;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "database-workflow-checks-native-e2e");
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
  results.push({ name, pass: same(native, expected), nativeUsed: native !== undefined });
}

const results: CaseResult[] = [];

push(
  results,
  "new-answer-problems",
  parsed(
    newAnswerProblemsNative({
      beforeProblems: [{ code: "template", nodeId: "n1", text: "old problem" }],
      appliedProblems: [
        { code: "template", nodeId: "n1", text: "old problem" },
        { code: "check", nodeId: "n2", text: "bad check" },
      ],
      ids: [["myNode", "n2"]],
    }),
  ),
  { refusal: "Node myNode: bad check", notes: [] },
);
push(
  results,
  "check-agent-step-model",
  checkAgentStepModelNative({
    kind: "agent",
    patch: { model: "gpt-x" },
    op: 3,
    stepModelFields: ["provider", "model", "effort"],
  }),
  "Op 3: an agent step runs on its agent's model, so it has no model. For another model, add an llm step.",
);
push(
  results,
  "check-agent-step-model-ok",
  checkAgentStepModelNative({ kind: "agent", patch: { task: "do it" }, op: 1, stepModelFields: ["provider", "model"] }),
  null,
);
push(
  results,
  "check-media-bad-model",
  checkMediaNative({
    nodeKind: "image",
    op: 2,
    mediaPresent: false,
    mediaShown: "",
    mediaKinds: ["image", "video"],
    modelShown: "unknown-model",
    catalogSource: false,
    mediaKind: "image",
    knownModels: ["img-1", "img-2"],
  }),
  'Op 2: model "unknown-model" cannot make image. Leave out model, or set one of: img-1, img-2.',
);

push(results, "validate-registry-ok", databaseSchema({ op: "validateMigrationRegistry", versions: [8, 9, 10], baseline: 8 }), "");
push(
  results,
  "validate-registry-gap",
  databaseSchema({ op: "validateMigrationRegistry", versions: [8, 10], baseline: 8 }),
  "OpenBot database migrations must be contiguous from version 8; expected 9.",
);
push(
  results,
  "validate-applied-ok",
  databaseSchema({ op: "validateAppliedVersions", versions: [8, 9, 10], baseline: 8, latest: 10 }),
  "",
);
push(
  results,
  "validate-applied-missing",
  databaseSchema({ op: "validateAppliedVersions", versions: [8, 10], baseline: 8, latest: 10 }),
  "missing:9",
);
push(results, "latest-applied", databaseSchema({ op: "latestAppliedVersion", versions: [3, 8, 9], baseline: 8 }), "9");
push(
  results,
  "assert-foreign-keys-ok",
  databaseSchema({ op: "assertForeignKeys", violations: [["t1.fk", 2]], before: [["t1.fk", 2]] }),
  '[["t1.fk",2]]',
);
push(
  results,
  "assert-foreign-keys-added",
  databaseSchema({ op: "assertForeignKeys", violations: [["t1.fk", 5]], before: [["t1.fk", 2]] }),
  "OpenBot database migration produced 3 foreign-key violation(s) in t1.fk.",
);

push(results, "cell-value-text", cellValue("hello world", 5), "hello…");
push(results, "cell-value-bigint", cellValue(BigInt("9007199254740993"), 10), "9007199254740993");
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
  throw new Error(`${report.failed} database/workflow check case(s) differ. See ${join(outDir, "report.json")}`);
}
process.exit(0);
process.exit(0);
process.exit(0);
