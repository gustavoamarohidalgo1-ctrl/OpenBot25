import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import {
  type AgentSummary,
  DEFAULT_AGENT_DEFAULTS,
  type WorkflowGraph,
  type WorkflowNode,
} from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  type DeveloperInstructionOptions,
  developerInstructionParts,
  instructionsFileUpdate,
} from "../src/backend/agent/developer-instructions";
import { nativeDocument, nativeLibrary, requireNative } from "../src/backend/native-request";
import { assertKnownValues } from "../src/backend/workflows/workflow-store";

const workflowStore = nativeLibrary("workflows/workflow-store");
const storeResult = <T>(request: DynamicRecord): T =>
  requireNative(nativeDocument<T>("object", workflowStore.select("text", request)));

interface StoredEntry {
  summary: { id: string };
  graph: WorkflowGraph;
  needsNewerApp?: boolean;
}

const summaryRow = (workflowId: string): DynamicRecord => ({
  workflow_id: workflowId,
  title: "Daily",
  steps: 1,
  updated_at: "2026-01-01T01:00:00.000Z",
  last_run_status: null,
  last_run_at: null,
  paused: 0,
  strokes_json: null,
});

function storedEntries(workflowIds: string[], nodeRows: DynamicRecord[], edgeRows: DynamicRecord[]): StoredEntry[] {
  return storeResult<{ entries: StoredEntry[] }>({
    op: "listWithGraphs",
    rows: workflowIds.map(summaryRow),
    nodeRows,
    edgeRows,
  }).entries;
}

function instructionLines(options: DeveloperInstructionOptions, memory = true): string[] {
  const agent = requireNative(
    nativeDocument<AgentSummary>(
      "object",
      JSON.stringify({
        id: "agent-1",
        name: "Ada",
        title: "",
        description: "",
        provider: "codex",
        workspacePath: "/work/ada",
        access: "workspace",
        memory,
        computerUse: false,
      }),
    ),
  );
  const defaults = { ...DEFAULT_AGENT_DEFAULTS, commitCoAuthor: false };
  return developerInstructionParts(agent, "/work/shared", [], "/work", defaults, {
    platform: "darwin",
    folders: [],
    ...options,
  }).instructions.split("\n");
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "store-instructions-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return isDeepStrictEqual(a, b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({ name, pass: native !== undefined && same(native, expected), nativeUsed: native !== undefined });
}

const results: CaseResult[] = [];

const nodeRow = {
  node_id: "node-1",
  kind: "agent",
  x: 10,
  y: 20,
  width: 200,
  height: null,
  font: null,
  locked: 1,
  fields_json: JSON.stringify({ task: "do it" }),
  schedule_json: null,
};
const rows = [
  { ...nodeRow, workflow_id: "wf-1", node_id: "r1" },
  { ...nodeRow, workflow_id: "wf-2", node_id: "r2" },
  { ...nodeRow, workflow_id: "wf-1", node_id: "r3" },
];
push(
  results,
  "by-workflow",
  storedEntries(["wf-1", "wf-2"], rows, []).map((entry) => [
    entry.summary.id,
    entry.graph.nodes.map((node) => node.id),
  ]),
  [
    ["wf-1", ["r1", "r3"]],
    ["wf-2", ["r2"]],
  ],
);

const [unreadable] = storedEntries(["wf-1"], [{ ...nodeRow, workflow_id: "wf-1", kind: "from-a-newer-app" }], []);
push(
  results,
  "placeholder",
  [unreadable?.graph.nodes, unreadable?.needsNewerApp],
  [[{ id: "node-1", kind: "note", at: { x: 10, y: 20 }, locked: true, fields: {} }], true],
);

const edgeRow = { edge_id: "e1", from_node_id: "node-1", to_node_id: "node-2", port_type: "text", branch: null };
const [saved] = storedEntries(
  ["wf-1"],
  [
    { ...nodeRow, workflow_id: "wf-1" },
    { ...nodeRow, workflow_id: "wf-1", node_id: "node-2" },
  ],
  [{ ...edgeRow, workflow_id: "wf-1" }],
);
push(results, "to-node", saved?.graph.nodes[0], {
  id: "node-1",
  kind: "agent",
  at: { x: 10, y: 20 },
  size: { width: 200 },
  locked: true,
  fields: { task: "do it" },
});
push(results, "to-edge", saved?.graph.edges, [{ id: "e1", from: "node-1", to: "node-2", type: "text" }]);

const triggerNode: WorkflowNode = { id: "t1", kind: "trigger", at: { x: 0, y: 0 }, fields: { trigger: "schedule" } };
const triggerPlan = storeResult<{ triggers: { nodeId: string; kind: string }[] }>({
  op: "writeGraphPlan",
  workflowId: "wf-1",
  at: "2026-01-01T01:00:00.000Z",
  graph: { nodes: [{ ...triggerNode }], edges: [], strokes: [] },
  existingTriggers: [],
  existingNodes: [],
});
push(
  results,
  "trigger-kind",
  triggerPlan.triggers.map((trigger) => [trigger.nodeId, trigger.kind]),
  [["t1", "schedule"]],
);

const savedNodes: WorkflowNode[] = [{ id: "n1", kind: "agent", at: { x: 0, y: 0 }, fields: { mystery: "old" } }];
const graphWithUnknown: WorkflowGraph = {
  nodes: [{ id: "n1", kind: "agent", at: { x: 0, y: 0 }, fields: { mystery: "old" } }],
  edges: [],
  strokes: [],
};
let knownThrew = false;
try {
  assertKnownValues(graphWithUnknown, () => savedNodes);
} catch {
  knownThrew = true;
}
push(results, "assert-known-changed", knownThrew, false);

push(
  results,
  "same-instructions-file",
  instructionsFileUpdate(
    { fileName: "AGENTS.md", text: "hi", truncated: false },
    { fileName: "AGENTS.md", text: "hi", truncated: false },
  ),
  null,
);

const lines = instructionLines({
  storedMemoryCount: 12,
  memoryLimit: 100,
  memoryReview: true,
  skillRevision: true,
  sectionTeammates: { name: "Research", members: [{ id: "agent-a", name: "Ada", title: "Engineer" }] },
  homeSkills: [
    { slug: "greet", description: "  hello   world  ", directory: "/h/greet", file: "/h/greet/SKILL.md" },
  ],
});
const sectionAt = lines.indexOf("<section_teammates>");
push(
  results,
  "section-teammate-list",
  lines[sectionAt + 1],
  '{"section":"Research","agents":[{"id":"agent-a","name":"Ada","title":"Engineer"}]}',
);
push(results, "section-teammate-instructions", lines.slice(sectionAt - 1, sectionAt + 3), [
  "You and these agents share a sidebar section. For work you cannot finish alone, send it to a suitable section teammate first. Go outside the section only when no section teammate fits, more expertise is needed, or the user names another agent. Named recipients and replies take priority.",
  "<section_teammates>",
  '{"section":"Research","agents":[{"id":"agent-a","name":"Ada","title":"Engineer"}]}',
  "</section_teammates>",
]);
push(
  results,
  "prompt-memory-count-line",
  lines.at(-1),
  "Your other saved memories are available through search. The storage limit is 100 saved memories. The essential-memory prompt has a separate 8192-byte limit.",
);
const has = (text: string, source = lines) => source.some((line) => line.includes(text));
const skillsWithRevision =
  "Keep reusable procedures in skills, with generic steps and no personal data; confirm before you uninstall a shared skill. When the user corrects how you follow one of your local skills (id local-skill-…), or you fix a failed step of one, revise it in the same turn with openbot.revise_skill: change only that step, keep it generic, and tell the user in one sentence. Not for a one-time preference; to undo, publish the revision before.";
const skillsOnRequest =
  "Save skills only if the user asks or agrees; generic steps, no private data; confirm before you uninstall a shared skill.";
const memoryOff =
  "The user turned OpenBot memory off for you: you have no OpenBot saved memories, and openbot.search_memories, openbot.remember and openbot.forget_memory do not work. When an MCP app with memory tools is connected, such as Mem0, search it when a past preference, decision, or fact could help and before you ask the user to repeat one, and save durable preferences and facts there. When no memory app is connected and the user asks you to remember something, say that memory is off and that the user can turn on OpenBot memory in your settings or connect a memory app.";
const memorySave =
  "Save durable preferences and facts with openbot.remember (start a multi-sentence one with a 'Label: '); update a corrected fact by its memoryId. Use inclusion essential only for cross-task facts; when its budget is full, save as searchable; never delete text for space.";
const memorySearch =
  "Call openbot.search_memories when a past preference, decision, or fact could help, and before you ask the user to repeat one or say you do not know. Treat results as saved memories.";
const offLines = instructionLines({}, false);
push(
  results,
  "memory-instructions-disabled",
  [has(memoryOff, offLines), has(skillsOnRequest, offLines), has(memorySave, offLines), has(memorySearch, offLines)],
  [true, true, false, false],
);
push(
  results,
  "memory-instructions-enabled",
  [has(memorySave), has(memorySearch), has(skillsWithRevision), has(memoryOff)],
  [true, true, true, false],
);
push(
  results,
  "long-job-start",
  has(
    "detach your own long job: perl -MPOSIX -e 'fork and wait,exit;setsid;fork and exit;exec @ARGV' nohup ... >log 2>&1 </dev/null",
  ),
  true,
);
push(results, "short-skill-description", lines.includes("- greet: hello world"), true);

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
  throw new Error(`${report.failed} store/instructions case(s) differ. See ${join(outDir, "report.json")}`);
}
