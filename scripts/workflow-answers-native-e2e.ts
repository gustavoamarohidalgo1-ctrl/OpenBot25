import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowAnswerField, WorkflowGraph, WorkflowNode } from "@openbot/contracts/ipc";
import {
  agentAnswerAsk,
  answerFixAsk,
  answerProblemNames,
  modelAnswerAsk,
  stepAnswerGap,
  toolAnswerFixAsk,
  withRunAnswerSpec,
  workflowAnswerJsonSchema,
} from "../src/backend/workflows/workflow-answers";
import { nativeAdapter } from "../src/backend/native-request";

const workflowAnswersOps = nativeAdapter("workflows/workflow-answers").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-answers-native-e2e");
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

const fields: WorkflowAnswerField[] = [
  { name: "title", type: "text", labels: [], optional: false },
  { name: "count", type: "number", labels: [], optional: true },
  { name: "level", type: "integer", labels: [], optional: false },
  { name: "ok", type: "yes/no", labels: [], optional: true },
  { name: "tags", type: "list", labels: [], optional: false },
  { name: "color", type: "choice", labels: ["red", "blue"], optional: true },
];

const problems = [
  { name: "title", problem: "missing" as const },
  { name: "tags", problem: "type" as const },
];

interface WiredOutcome {
  schema: unknown;
  modelAsk: string;
  agentAsk: string;
  toolFix: string;
  fix: string;
  names: string;
  emptyNames: string;
}

function wiredRun(): WiredOutcome {
  delete process.env.OPENBOT_WORKFLOW_ANSWERS_DISABLED;
  return {
    schema: workflowAnswerJsonSchema(fields),
    modelAsk: modelAnswerAsk(fields),
    agentAsk: agentAnswerAsk(fields),
    toolFix: toolAnswerFixAsk(fields, problems),
    fix: answerFixAsk(fields, problems),
    names: answerProblemNames(problems),
    emptyNames: answerProblemNames([]),
  };
}

const wiredActual = wiredRun();
record(
  "wired:builders",
  same(wiredActual.schema, {
    type: "object",
    properties: {
      title: { type: "string" },
      count: { type: "number" },
      level: { type: "integer" },
      ok: { type: "boolean" },
      tags: { type: "array", items: { type: "string" } },
      color: { type: "string", enum: ["red", "blue"] },
    },
    required: ["title", "level", "tags"],
    additionalProperties: false,
  }) &&
    wiredActual.modelAsk.includes("Answer with only one JSON object") &&
    wiredActual.agentAsk.includes("openbot.workflow_answer") &&
    wiredActual.toolFix.includes("Call workflow_answer again") &&
    wiredActual.fix.includes("Send only the corrected JSON object") &&
    wiredActual.names === "title, tags" &&
    wiredActual.emptyNames === "",
  true,
);

const typedCases: Array<{ flags: boolean[]; expected: boolean }> = [
  { flags: [], expected: false },
  { flags: [true, true], expected: false },
  { flags: [true, false], expected: true },
  { flags: [false], expected: true },
];

for (const entry of typedCases) {
  const native = workflowAnswersOps.hasTypedAnswerSourceNative(entry.flags);
  record(`typed:${entry.flags.join(",")}`, native === entry.expected, native !== undefined);
}

function nodeOf(kind: WorkflowNode["kind"], fields: WorkflowNode["fields"]): WorkflowNode {
  return { id: "n1", kind, at: { x: 0, y: 0 }, fields };
}

const baseNode = nodeOf("agent", { task: "hi", answer: "old" });
const specNode = nodeOf("agent", { answer: "new spec" });
const bareRunNode = nodeOf("agent", {});
const otherKindNode = nodeOf("prompt", { answer: "x" });

interface SpecOutcome {
  replaced: WorkflowNode["fields"];
  stripped: WorkflowNode["fields"];
  missing: WorkflowNode["fields"];
  mismatch: WorkflowNode["fields"];
}

function specRun(): SpecOutcome {
  delete process.env.OPENBOT_WORKFLOW_ANSWERS_DISABLED;
  return {
    replaced: withRunAnswerSpec(baseNode, specNode).fields,
    stripped: withRunAnswerSpec(baseNode, bareRunNode).fields,
    missing: withRunAnswerSpec(baseNode, undefined).fields,
    mismatch: withRunAnswerSpec(baseNode, otherKindNode).fields,
  };
}

const specActual = specRun();
record(
  "wired:run-spec",
  same(specActual, {
    replaced: { task: "hi", answer: "new spec" },
    stripped: { task: "hi" },
    missing: { task: "hi", answer: "old" },
    mismatch: { task: "hi", answer: "old" },
  }),
  true,
);

process.env.OPENBOT_WORKFLOW_ANSWERS_DISABLED = "1";
let disabledThrows = false;
try {
  modelAnswerAsk(fields);
} catch {
  disabledThrows = true;
}
let disabledTypedThrows = false;
try {
  workflowAnswersOps.hasTypedAnswerSourceNative([false]);
} catch {
  disabledTypedThrows = true;
}
delete process.env.OPENBOT_WORKFLOW_ANSWERS_DISABLED;
record("disabled:native-required", disabledThrows && disabledTypedThrows, true);

const accents = { título: "Canción 👍", nota: "“sí”\u00a0" };
record(
  "unicode:unwrapped",
  same(workflowAnswersOps.unwrappedAnswerNative.document("object", ["título"], { answer: accents }), accents),
  true,
);
record("unicode:names", workflowAnswersOps.answerProblemNamesNative(["título", "👍"]) === "título, 👍", true);
record(
  "unicode:schema",
  same(
    workflowAnswerJsonSchema([{ name: "título", type: "choice", labels: ["sí", "no 👍"], optional: false }]).properties,
    { título: { type: "string", enum: ["sí", "no 👍"] } },
  ),
  true,
);

function gapGraph(prompt: string): { graph: WorkflowGraph; step: WorkflowNode } {
  const step: WorkflowNode = { id: "n3", kind: "llm", at: { x: 0, y: 0 }, fields: { prompt } };
  const source = (id: string): WorkflowNode => ({
    id,
    kind: "llm",
    at: { x: 0, y: 0 },
    fields: { prompt: "Sort it.", answer: "title: text\nnote?: text" },
  });
  const graph: WorkflowGraph = {
    nodes: [source("n1"), source("n2"), step],
    edges: [
      { id: "e1", from: "n1", to: "n3", type: "text" },
      { id: "e2", from: "n2", to: "n3", type: "text" },
    ],
    strokes: [],
  };
  return { graph, step };
}

const answerGap = (prompt: string, ended: readonly string[]) => {
  const { graph, step } = gapGraph(prompt);
  return stepAnswerGap(graph, step, (nodeId) => ended.includes(nodeId));
};
const gapCases: readonly { name: string; gap: unknown; expected: unknown }[] = [
  { name: "setup", gap: answerGap("Use {{other}}.", []), expected: { kind: "setup", names: "other" } },
  { name: "none", gap: answerGap("Say hi.", ["n1", "n2"]), expected: null },
  {
    name: "sources-ended",
    gap: answerGap("Use {{title}}.", ["n1", "n2"]),
    expected: { kind: "source", names: "title" },
  },
  { name: "one-source-ended", gap: answerGap("Use {{title}}.", ["n1"]), expected: null },
  { name: "optional-ended", gap: answerGap("Use {{note}}.", ["n1", "n2"]), expected: null },
];
for (const { name, gap, expected } of gapCases) record(`gap:${name}`, same(gap, expected), true);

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
  throw new Error(`${report.failed} workflow answer case(s) differ. See ${join(outDir, "report.json")}`);
}
