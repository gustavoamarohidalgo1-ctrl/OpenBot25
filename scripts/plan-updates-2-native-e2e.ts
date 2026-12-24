import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("agent/plan-updates");
function foldClaudePlanCallNative(
  steps: readonly (readonly [string, unknown])[],
  creates: readonly string[],
  call: { readonly id: string; readonly name: string; readonly input: unknown },
): string | undefined {
  return callNative.select("text", {
    op: "foldClaudePlan",
    steps: steps.map(([id, step]) => [id, step]),
    creates: [...creates],
    callId: call.id,
    callName: call.name,
    input: call.input,
  });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "plan-updates-2-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, native: string | undefined, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(parseNative(native)) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check(
  "todo-write",
  foldClaudePlanCallNative([], [], {
    id: "c1",
    name: "TodoWrite",
    input: {
      todos: [
        { content: "First", status: "completed" },
        { content: "Second", activeForm: "Doing second" },
        { nope: 1 },
      ],
    },
  }),
  {
    kind: "steps",
    steps: [
      ["todo-0", { step: "First", status: "completed" }],
      ["todo-1", { step: "Second", status: "pending", activeText: "Doing second" }],
    ],
    creates: [],
  },
);
check(
  "task-create",
  foldClaudePlanCallNative([], [], { id: "t9", name: "TaskCreate", input: { subject: "Write tests" } }),
  { kind: "steps", steps: [["t9", { step: "Write tests", status: "pending" }]], creates: ["t9"] },
);
check(
  "task-update-delete",
  foldClaudePlanCallNative([["t9", { step: "Write tests", status: "pending" }]], ["t9"], {
    id: "c2",
    name: "TaskUpdate",
    input: { taskId: "t9", status: "deleted" },
  }),
  { kind: "steps", steps: [], creates: ["t9"] },
);
check(
  "task-update-untracked",
  foldClaudePlanCallNative([], [], { id: "c3", name: "TaskUpdate", input: { taskId: "zz" } }),
  { kind: "untracked", steps: [], creates: [] },
);
check("plan-none", foldClaudePlanCallNative([], [], { id: "c4", name: "Other", input: {} }), {
  kind: "null",
  steps: [],
  creates: [],
});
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
  throw new Error(`${report.failed} plan updates 2 case(s) differ. See ${join(outDir, "report.json")}`);
}
