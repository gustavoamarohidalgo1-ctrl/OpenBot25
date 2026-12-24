import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ErrorCode, McpError } from "@modelcontextprotocol/sdk/types.js";
import type { WorkflowAnswerField, WorkflowAnswerValue } from "@openbot/contracts/ipc";
import { workflowAnswerTemplateText, workflowAnswerValueText } from "@openbot/contracts/ipc";

import { isConnectionClosed } from "../src/backend/mcp-probe";
import type { TemplateReader } from "../src/backend/workflows/workflow-answers";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const workflowAnswersOps = nativeAdapter("workflows/workflow-answers").required;
const { isConnectionClosedNative } = nativeInlineAdapter("mcp-probe", "openbot_native_mcp_probe_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-reader-native-e2e");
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

function readerText(
  reader: TemplateReader,
  field: WorkflowAnswerField,
  value: WorkflowAnswerValue | undefined,
): string {
  const native = workflowAnswersOps.readerTextNative({
    reader,
    modelText: workflowAnswerTemplateText(field, value),
    linesText: reader === "lines" && Array.isArray(value) ? value.join("\n") : null,
    valueText: workflowAnswerValueText(value),
  });
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const field: WorkflowAnswerField = { name: "color", type: "choice", labels: ["red", "blue"], optional: false };
push(
  results,
  "reader-model",
  workflowAnswersOps.readerTextNative({
    reader: "model",
    modelText: workflowAnswerTemplateText(field, "red"),
    linesText: null,
    valueText: workflowAnswerValueText("red"),
  }),
  readerText("model", field, "red"),
);
push(
  results,
  "reader-lines",
  workflowAnswersOps.readerTextNative({
    reader: "lines",
    modelText: workflowAnswerTemplateText(field, ["a", "b"]),
    linesText: "a\nb",
    valueText: workflowAnswerValueText(["a", "b"]),
  }),
  readerText("lines", field, ["a", "b"]),
);
push(
  results,
  "reader-person",
  workflowAnswersOps.readerTextNative({
    reader: "person",
    modelText: "model text",
    linesText: null,
    valueText: workflowAnswerValueText(42),
  }),
  readerText("person", field, 42),
);

push(
  results,
  "connection-closed",
  isConnectionClosedNative(true, -32000),
  isConnectionClosed(new McpError(ErrorCode.ConnectionClosed, "closed")),
);
push(
  results,
  "connection-open",
  isConnectionClosedNative(true, -32603),
  isConnectionClosed(new McpError(-32603, "other")),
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
  throw new Error(`${report.failed} workflow reader case(s) differ. See ${join(outDir, "report.json")}`);
}
