import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeLibrary } from "../src/backend/native-request";

const history = nativeLibrary("provider-history-import");
const historyNative =
  <K extends "record" | "text" | "nullableText">(kind: K, op: string) =>
  (input: object = {}) =>
    history.select(kind, { op, ...input });
const importResumeKeyNative = historyNative("nullableText", "importResumeKey");
const fragmentRouteNative = historyNative("record", "fragmentRoute");
const markStateNative = historyNative("nullableText", "markState");
const storedReportSqlNative = historyNative("text", "storedReportSql");
const liveTurnIdNative = historyNative("text", "liveTurnId");
const importPagePlanNative = historyNative("record", "pagePlan");
const turnMessagesPlanNative = historyNative("record", "turnMessagesPlan");
const routineTurnStepNative = historyNative("record", "routineTurnStep");
const routineAnswerDecisionNative = historyNative("text", "routineAnswerDecision");
const compactionStepNative = historyNative("record", "compactionStep");
const storedTurnQueryNative = historyNative("record", "storedTurnQuery");
const storedTurnIndexesNative = (decoded: readonly unknown[]) =>
  history.select("numbers", { op: "storedTurnPlan", decoded });

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-history-import-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];

function check(name: string, actual: unknown, expected: unknown): void {
  let pass = false;
  try {
    deepStrictEqual(actual, expected);
    pass = true;
  } catch {
    pass = false;
  }
  results.push({ name, pass, nativeUsed: actual !== undefined });
}

check("resume-key", importResumeKeyNative({ stateComplete: true, waiting: false, sessionId: "s", createdAt: "t" }), "s:t");
check("resume-key-from", importResumeKeyNative({ stateComplete: true, waiting: true, sessionId: "s", createdAt: "t" }), null);

const baseState = {
  routineState: "unset" as const,
  requestsOnly: true,
  replied: true,
  markers: 0,
  reported: false,
  filler: false,
  failureReported: false,
  imageGenerated: false,
  noUpdateCalled: false,
  needsNoUpdate: false,
};

check("fragment-incomplete", fragmentRouteNative({
  providerCovered: false,
  turnWaits: false,
  seen: false,
  rewritten: false,
  complete: false,
  turnImported: false,
  compactedItems: false,
  rewroteItems: true,
  recordsOnly: false,
}), { action: "continue", providerCovered: false, turnWaits: false, seen: true, rewritten: true });
check("fragment-wait", fragmentRouteNative({
  providerCovered: false,
  turnWaits: false,
  seen: true,
  rewritten: false,
  complete: true,
  turnImported: false,
  compactedItems: true,
  rewroteItems: true,
  recordsOnly: false,
}), { action: "wait", providerCovered: true, turnWaits: true, seen: true, rewritten: false });
check("fragment-drop", fragmentRouteNative({
  providerCovered: false,
  turnWaits: true,
  seen: true,
  rewritten: true,
  complete: true,
  turnImported: false,
  compactedItems: true,
  rewroteItems: false,
  recordsOnly: false,
}), { action: "drop-compacted", providerCovered: true, turnWaits: true, seen: true, rewritten: true });
check("fragment-records", fragmentRouteNative({
  providerCovered: true,
  turnWaits: false,
  seen: false,
  rewritten: false,
  complete: true,
  turnImported: false,
  compactedItems: false,
  rewroteItems: false,
  recordsOnly: true,
}), { action: "records", providerCovered: true, turnWaits: false, seen: true, rewritten: false });
check("fragment-import", fragmentRouteNative({
  providerCovered: false,
  turnWaits: false,
  seen: true,
  rewritten: false,
  complete: true,
  turnImported: false,
  compactedItems: false,
  rewroteItems: false,
  recordsOnly: false,
}), { action: "import", providerCovered: true, turnWaits: false, seen: true, rewritten: false });
check("fragment-imported", fragmentRouteNative({
  providerCovered: false,
  turnWaits: false,
  seen: true,
  rewritten: false,
  complete: true,
  turnImported: true,
  compactedItems: false,
  rewroteItems: false,
  recordsOnly: false,
}), { action: "continue", providerCovered: true, turnWaits: false, seen: true, rewritten: false });

check("mark-null", markStateNative({
  providerCovered: false,
  retired: false,
  currentState: "active",
  turnWaits: false,
}), null);
check("mark-active", markStateNative({
  providerCovered: false,
  retired: true,
  currentState: "pending",
  turnWaits: true,
}), "active");
check("mark-complete", markStateNative({
  providerCovered: true,
  retired: false,
  currentState: "pending",
  turnWaits: false,
}), "complete");

check("stored-report-sql", storedReportSqlNative(),
  "SELECT 1 AS found FROM projection_thread_messages\n       WHERE thread_id = ? AND turn_id = ? AND author = 'assistant'\n         AND (item_type = 'question_prompt' OR json_array_length(message_json, '$.attachments') > 0)\n       LIMIT 1");

check("live-turn-fragment", liveTurnIdNative({
  fragmentLiveTurnId: "live",
  providerClaude: false,
  storedPromptTurnId: "stored",
  fragmentTurnId: "frag",
}), "live");
check("live-turn-stored", liveTurnIdNative({
  fragmentLiveTurnId: null,
  providerClaude: true,
  storedPromptTurnId: "stored",
  fragmentTurnId: "frag",
}), "stored");
check("live-turn-fallback", liveTurnIdNative({
  fragmentLiveTurnId: null,
  providerClaude: true,
  storedPromptTurnId: null,
  fragmentTurnId: "frag",
}), "frag");

check("page-plan", importPagePlanNative({ pageIndexes: [1, 2], afterIndex: 0, pageLimit: 5 }),
  { complete: true, repeated: false, itemOffset: 1, throughItemIndex: 2 });
check("page-plan-repeated", importPagePlanNative({ pageIndexes: [0], afterIndex: 0, pageLimit: 5 }),
  { complete: true, repeated: true, itemOffset: 0, throughItemIndex: 0 });
check("page-plan-empty", importPagePlanNative({ pageIndexes: [], afterIndex: -1, pageLimit: 50 }),
  { complete: true, repeated: false, itemOffset: 0, throughItemIndex: null });
check("page-plan-full", importPagePlanNative({
  pageIndexes: Array.from({ length: 50 }, (_, index) => index),
  afterIndex: -1,
  pageLimit: 50,
}), { complete: false, repeated: false, itemOffset: 0, throughItemIndex: 49 });

check("messages-plan-quiet", turnMessagesPlanNative({
  liveTurnId: "live",
  fragmentTurnId: "frag",
  routine: "quiet",
  provider: "claude",
  narrationShown: [],
  messages: [
    { id: "u1", author: "user", text: "go", turnId: "frag" },
    { id: "frag:assistant:1", author: "assistant", text: "Working on it now.", itemType: "commentary", turnId: "frag" },
    { id: "frag:assistant:2", author: "assistant", text: "Working on it now.", itemType: "commentary", turnId: "frag" },
    { id: "a1", author: "assistant", text: "Real answer.", status: "completed" },
    { id: "frag:assistant:3", author: "assistant", text: "[[no-update]]", itemType: "commentary" },
  ],
}), {
  actions: ["keep", "quiet", "drop", "quiet", "drop"],
  rewrites: [true, true, false, false, false],
  redacts: [false, true, false, true, false],
  narrationShown: ["Working on it now."],
});

check("messages-plan-replied", turnMessagesPlanNative({
  liveTurnId: "t",
  fragmentTurnId: "t",
  routine: "replied",
  provider: "codex",
  narrationShown: [],
  messages: [
    { id: "m1", author: "assistant", text: "empty" },
    { id: "m2", author: "assistant", text: "real reply" },
    { id: "m3", author: "assistant", text: "note", itemType: "commentary" },
  ],
}), {
  actions: ["drop", "quiet", "drop"],
  rewrites: [false, false, false],
  redacts: [false, true, false],
  narrationShown: [],
});

check("messages-plan-image", turnMessagesPlanNative({
  liveTurnId: "t",
  fragmentTurnId: "t",
  routine: "image",
  provider: "codex",
  narrationShown: [],
  messages: [
    { id: "m1", author: "assistant", text: "caption" },
    { id: "m2", author: "assistant", text: "commentary text", itemType: "commentary" },
  ],
}), {
  actions: ["drop", "keep"],
  rewrites: [false, false],
  redacts: [false, true],
  narrationShown: [],
});

check("messages-plan-none", turnMessagesPlanNative({
  liveTurnId: "live",
  fragmentTurnId: "frag",
  routine: null,
  provider: "codex",
  narrationShown: ["kept"],
  messages: [
    { id: "m1", author: "assistant", text: "hello", turnId: "frag" },
    { id: "m2", author: "user", text: "hi", turnId: "frag" },
  ],
}), {
  actions: ["keep", "keep"],
  rewrites: [true, true],
  redacts: [true, false],
  narrationShown: ["kept"],
});

const quietStep = routineTurnStepNative({
  state: null,
  afterIndex: -1,
  pageLimit: 50,
  quietTeammateThread: true,
  entries: [
    {
      itemIndex: 0,
      item: { type: "userMessage", clientId: "d1" },
      delivery: {
        id: "d1",
        status: "completed",
        error: null,
        recipientAgentId: "me",
        expectsReply: true,
        replyToMessageId: null,
        sender: { kind: "agent", agentId: "peer" },
      },
      answered: true,
      continues: false,
      replied: false,
      routineQuiet: false,
      followsUp: false,
    },
    {
      itemIndex: 1,
      item: { type: "agentMessage", text: "[[no-update]]" },
      delivery: null,
      answered: false,
      continues: false,
      replied: false,
      routineQuiet: false,
      followsUp: false,
    },
    {
      itemIndex: 2,
      item: { type: "toolCall", name: "mcp__openbot__routine_no_update" },
      delivery: null,
      answered: false,
      continues: false,
      replied: false,
      routineQuiet: false,
      followsUp: false,
    },
    {
      itemIndex: 3,
      item: { type: "imageGeneration" },
      delivery: null,
      answered: false,
      continues: false,
      replied: false,
      routineQuiet: false,
      followsUp: false,
    },
    {
      itemIndex: 4,
      item: { type: "agentMessage", text: "No output" },
      delivery: null,
      answered: false,
      continues: false,
      replied: false,
      routineQuiet: false,
      followsUp: false,
    },
  ],
});
check("routine-step-stop", quietStep, {
  action: "stop",
  state: {
    routineState: "true",
    requestsOnly: true,
    replied: false,
    markers: 1,
    reported: false,
    filler: true,
    failureReported: false,
    imageGenerated: true,
    noUpdateCalled: true,
    needsNoUpdate: false,
  },
  afterIndex: -1,
});
check("routine-answer-decision", routineAnswerDecisionNative({
  state: quietStep?.state,
  storedReport: false,
}), "image");

const routineAnswer = (flags: object, routineState = "true") =>
  routineAnswerDecisionNative({
    state: {
      ...baseState,
      routineState,
      needsNoUpdate: false,
      noUpdateCalled: false,
      failureReported: false,
      imageGenerated: false,
      requestsOnly: false,
      replied: false,
      filler: false,
      reported: false,
      markers: 0,
      ...flags,
    },
    storedReport: false,
  });
check("routine-decision-none", routineAnswer({ requestsOnly: true, replied: true }, "false"), "none");
check(
  "routine-decision-image",
  routineAnswer({ noUpdateCalled: true, imageGenerated: true, requestsOnly: true }),
  "image",
);
check("routine-decision-quiet-markers", routineAnswer({ markers: 2 }), "quiet");

const noneStep = routineTurnStepNative({
  state: null,
  afterIndex: -1,
  pageLimit: 50,
  quietTeammateThread: true,
  entries: [{
    itemIndex: 0,
    item: { type: "userMessage", clientId: "d2" },
    delivery: {
      id: "d2",
      status: "completed",
      error: null,
      recipientAgentId: "me",
      sender: { kind: "user" },
    },
    answered: false,
    continues: false,
    replied: false,
    routineQuiet: false,
    followsUp: false,
  }],
});
check("routine-step-none", noneStep, {
  action: "none",
  state: {
    routineState: "false",
    requestsOnly: false,
    replied: false,
    markers: 0,
    reported: false,
    filler: false,
    failureReported: false,
    imageGenerated: false,
    noUpdateCalled: false,
    needsNoUpdate: false,
  },
  afterIndex: -1,
});

check("routine-step-continue", routineTurnStepNative({
  state: null,
  afterIndex: -1,
  pageLimit: 2,
  quietTeammateThread: true,
  entries: [
    {
      itemIndex: 0,
      item: { type: "userMessage", clientId: "d3" },
      delivery: {
        id: "d3",
        status: "completed",
        error: "boom",
        recipientAgentId: "me",
        sender: { kind: "routine" },
      },
      answered: false,
      continues: false,
      replied: false,
      routineQuiet: true,
      followsUp: false,
    },
    {
      itemIndex: 3,
      item: { type: "agentMessage", text: "   [SILENT]  " },
      delivery: null,
      answered: false,
      continues: false,
      replied: false,
      routineQuiet: false,
      followsUp: false,
    },
  ],
}), {
  action: "continue",
  state: {
    routineState: "true",
    requestsOnly: false,
    replied: false,
    markers: 1,
    reported: false,
    filler: false,
    failureReported: true,
    imageGenerated: false,
    noUpdateCalled: false,
    needsNoUpdate: false,
  },
  afterIndex: 3,
});

check("compaction-first", compactionStepNative({
  rows: 0,
  bytes: 0,
  batches: 0,
  afterRowId: 0,
  lastRowId: 5,
  batchRows: 2,
  batchBytes: 10,
}), { done: false, rows: 2, bytes: 10, batches: 1, afterRowId: 5 });
check("compaction-next", compactionStepNative({
  rows: 2,
  bytes: 10,
  batches: 1,
  afterRowId: 5,
  lastRowId: 8,
  batchRows: 3,
  batchBytes: 20,
}), { done: false, rows: 5, bytes: 30, batches: 2, afterRowId: 8 });
check("compaction-done", compactionStepNative({
  rows: 5,
  bytes: 30,
  batches: 2,
  afterRowId: 8,
  lastRowId: null,
  batchRows: 0,
  batchBytes: 0,
}), { done: true, rows: 5, bytes: 30, batches: 2, afterRowId: 8 });

check("stored-turn-query", storedTurnQueryNative({
  turnId: "t",
  identityIds: ["a", "t:assistant", "b"],
  importedIds: ["b", "c"],
}), { ids: ["t:assistant", "t:reasoning", "a", "b", "c"], placeholders: "?, ?, ?, ?, ?" });
check("stored-turn-indexes", storedTurnIndexesNative([
  { id: "m1", text: "first" },
  { id: "m2", text: "one" },
  { id: "m1", text: "second" },
  { text: "missing id" },
  { id: "m2", text: "two" },
]), [2, 4, 3]);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} provider-history-import-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
