import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const workflowAnswersOps = nativeAdapter("workflows/workflow-answers").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-answer-flow-native-e2e");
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
  "given-answers-sorted",
  parsed(
    workflowAnswersOps.givenAnswersNative([
      { source: { node: { id: "n2" } }, status: "done", output: "second", sequence: 20, answer: { b: 2 } },
      { source: { node: { id: "n1" } }, status: "done", output: "first", sequence: 10, answer: { a: 1 } },
      { source: { node: { id: "n3" } }, status: "running", output: "later", sequence: 5, answer: null },
      { source: { node: { id: "n4" } }, status: "done", output: "", sequence: 1, answer: {} },
    ]),
  ),
  [
    { source: { node: { id: "n1" } }, answer: { a: 1 } },
    { source: { node: { id: "n2" } }, answer: { b: 2 } },
  ],
);

push(
  results,
  "template-values",
  parsed(
    workflowAnswersOps.templateValuesNative({
      initialNames: ["color", "size"],
      entries: [
        { name: "color", present: true, text: "red" },
        { name: "size", present: false, text: "" },
        { name: "extra", present: true, text: "x" },
        { name: "color", present: true, text: "blue" },
      ],
    }),
  ),
  [
    ["color", "blue"],
    ["size", ""],
    ["extra", "x"],
  ],
);

push(
  results,
  "readable-inputs",
  parsed(
    workflowAnswersOps.readableAnswerInputsNative({
      entries: [
        { key: "raw one", lines: "clean one" },
        { key: "raw two", lines: "clean two" },
      ],
      inputs: ["raw one", "other", " raw two ", "raw one"],
    }),
  ),
  ["clean one", "other", "clean two", "clean one"],
);
push(
  results,
  "readable-inputs-empty",
  parsed(workflowAnswersOps.readableAnswerInputsNative({ entries: [], inputs: ["keep", "me"] })),
  ["keep", "me"],
);

const event = { id: "evt-1", data: { color: "red", tags: ["a", "b"] } };
push(
  results,
  "webhook-event-ok",
  parsed(
    workflowAnswersOps.webhookAnswerEventNative({
      fieldsEmpty: false,
      problems: [],
      answer: { color: "red", tags: ["a", "b"] },
      event,
    }),
  ),
  { event: { id: "evt-1", data: { color: "red", tags: ["a", "b"] } } },
);
push(
  results,
  "webhook-event-problems",
  parsed(
    workflowAnswersOps.webhookAnswerEventNative({
      fieldsEmpty: false,
      problems: [{ name: "color", problem: "missing" }],
      answer: {},
      event,
    }),
  ),
  { problems: [{ name: "color", problem: "missing" }] },
);
push(
  results,
  "webhook-event-no-fields",
  parsed(workflowAnswersOps.webhookAnswerEventNative({ fieldsEmpty: true, problems: [], answer: null, event })),
  { event },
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
  throw new Error(`${report.failed} workflow answer flow case(s) differ. See ${join(outDir, "report.json")}`);
}
