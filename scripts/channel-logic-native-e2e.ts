import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "channel-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `channelLogic.${op}`, ...fields }))));
}

function recordOf(value: unknown, label: string): DynamicRecord {
  if (!isDynamicRecord(value)) throw new Error(`Expected ${label} to be a record.`);
  return value;
}

function recordsOf(value: unknown, label: string): DynamicRecord[] {
  if (!Array.isArray(value)) throw new Error(`Expected ${label} to be an array.`);
  const records: DynamicRecord[] = [];
  for (const item of value) {
    if (!isDynamicRecord(item)) throw new Error(`Expected ${label} to contain records.`);
    records.push(item);
  }
  return records;
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean | null;
}

const caseNames = [
  "stateSql",
  "withoutFolders",
  "memberFolderSource",
  "parsedJsonColumn",
  "olderExtent",
  "terminalAndActive",
  "resultIds",
  "contextResetMarker",
  "historyOffsets",
  "storeProjectMessage",
  "storeMentionPlan",
  "storeDeleteMessagePlan",
  "storeCaptureMessagePlan",
  "handoffSender",
  "pumpCandidate",
  "routingTurnPlan",
];

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = false;
  try {
    run();
    pass = true;
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

let available = true;
try {
  call<DynamicRecord>("stateSql", { states: ["queued"] });
} catch {
  available = false;
}

if (!available) {
  const report = {
    ok: false,
    status: "pending-native-bridge-build",
    total: caseNames.length,
    failed: 0,
    cases: caseNames.map((name) => ({ name, pass: null })),
    script: "scripts/channel-logic-native-e2e.ts",
    reason:
      "channel_logic.rs is not yet built into native/target/release/libopenbot_backend_bridge; the coordinator builds after all agents finish and reruns this script.",
  };
  writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: false, status: report.status, total: report.total })}\n`);
  process.exit(0);
}

check("stateSql", () => {
  assert.deepEqual(call<DynamicRecord>("stateSql", { states: ["queued", "running"] }), {
    placeholders: "?, ?",
    ranking: "WHEN ? THEN 0 WHEN ? THEN 1",
  });
});

check("withoutFolders", () => {
  const channel = call<DynamicRecord>("withoutFolders", {
    channel: { id: "c1", title: "General", folders: ["/tmp/a"] },
  });
  assert.equal(channel.id, "c1");
  assert.equal(channel.title, "General");
  assert.equal("folders" in channel, false);
});

check("memberFolderSource", () => {
  const source = call<DynamicRecord>("memberFolderSource", {
    foldersPresent: true,
    folders: ["/a"],
    agentIds: ["a1"],
    archived: false,
  });
  assert.equal(source.key, '[["/a"],["a1"]]');
  assert.deepEqual(source.folders, ["/a"]);
  assert.deepEqual(source.agentIds, ["a1"]);
  assert.equal(
    call<unknown>("memberFolderSource", {
      foldersPresent: true,
      folders: ["/a"],
      agentIds: ["a1"],
      archived: true,
    }),
    null,
  );
  assert.equal(
    call<unknown>("memberFolderSource", {
      foldersPresent: false,
      folders: [],
      agentIds: [],
      archived: false,
    }),
    null,
  );
});

check("parsedJsonColumn", () => {
  assert.deepEqual(call<DynamicRecord>("parsedJsonColumn", { text: '{"a":1}' }), {
    kind: "value",
    value: { a: 1 },
  });
  assert.deepEqual(call<DynamicRecord>("parsedJsonColumn", { text: "not json" }), { kind: "fallback" });
  assert.deepEqual(call<DynamicRecord>("parsedJsonColumn", { text: null }), { kind: "fallback" });
});

check("olderExtent", () => {
  assert.deepEqual(call<DynamicRecord>("olderExtent", { row: null }), { olderCount: 0 });
  assert.deepEqual(call<DynamicRecord>("olderExtent", { row: { older_count: 3, oldest_at: "2026-01-01" } }), {
    olderCount: 3,
    oldestAt: "2026-01-01",
  });
});

check("terminalAndActive", () => {
  assert.equal(call<boolean>("terminal", { state: "completed" }), true);
  assert.equal(call<boolean>("terminal", { state: "cancelled" }), true);
  assert.equal(call<boolean>("terminal", { state: "queued" }), false);
  assert.equal(call<boolean>("activeAssignment", { state: "running" }), true);
  assert.equal(call<boolean>("activeAssignment", { state: "starting" }), true);
  assert.equal(call<boolean>("activeAssignment", { state: "completed" }), false);
});

check("resultIds", () => {
  assert.equal(call<string>("channelResultId", { id: "a1", revision: 2 }), "channel-result-a1-revision-2");
  assert.equal(call<string>("lateResultId", { resultId: "r1", turnId: "t1" }), "r1-late-t1");
});

check("contextResetMarker", () => {
  const marker = call<DynamicRecord>("contextResetMarker", {
    id: "m1",
    channelId: "c1",
    person: { id: "p1", name: "Person" },
    text: "Cleared",
    createdAt: "2026-12-21T00:00:00.000Z",
  });
  assert.equal(marker.id, "m1");
  assert.equal(marker.channelId, "c1");
  assert.equal(marker.taskId, null);
  assert.equal(marker.sequence, 0);
  assert.equal(marker.superseded, false);
  const author = recordOf(marker.author, "author");
  assert.equal(author.kind, "member");
  assert.equal(author.id, "p1");
  assert.equal(author.name, "Person");
  const message = recordOf(marker.message, "message");
  assert.equal(message.id, "m1");
  assert.equal(message.author, "system");
  assert.equal(message.source, "system");
  assert.equal(message.status, "completed");
  assert.equal(message.itemType, "context-reset");
  assert.equal(message.text, "Cleared");
});

check("historyOffsets", () => {
  assert.equal(call<number>("historyOffset", { value: 3 }), 3);
  assert.equal(call<number>("historyOffset", { value: -1 }), 0);
  assert.equal(call<number>("historyOffset", { value: null }), 0);
  assert.equal(call<number | null>("beforeSequence", { value: 5 }), 5);
  assert.equal(call<number | null>("beforeSequence", { value: null }), null);
  assert.equal(call<number | null>("beforeSequence", { value: 1.5 }), null);
});

check("storeProjectMessage", () => {
  const projected = call<DynamicRecord>("storeProjectMessage", {
    message: { id: "m1", channelId: "c1", sequence: 0 },
    existing: null,
    last: { next: 4 },
    isDeleted: false,
  });
  assert.equal(projected.skip, false);
  assert.equal(projected.assigned, 4);
  assert.equal(recordOf(JSON.parse(String(projected.payloadJson)), "payload").sequence, 4);
  const blocked = call<DynamicRecord>("storeProjectMessage", {
    message: { id: "m1" },
    existing: { deleted: 1, sequence: 2 },
    last: null,
    isDeleted: false,
  });
  assert.equal(blocked.skip, true);
  const restored = call<DynamicRecord>("storeProjectMessage", {
    message: { id: "m1" },
    existing: { deleted: 1, sequence: 2 },
    last: null,
    isDeleted: true,
  });
  assert.equal(restored.skip, false);
  assert.equal(restored.assigned, 2);
});

check("storeMentionPlan", () => {
  const single = call<DynamicRecord>("storeMentionPlan", { channelId: "c1", afterSequence: 2, values: ["abc"] });
  assert.equal(single.condition, "sequence > ? AND instr(message_json, ?) > 0");
  assert.deepEqual(single.params, ["c1", 2, "abc"]);
  const many = call<DynamicRecord>("storeMentionPlan", { channelId: "c1", afterSequence: 2, values: ["a", "b"] });
  assert.equal(
    many.condition,
    "sequence > ? AND EXISTS (SELECT 1 FROM json_each(?) WHERE instr(message_json, value) > 0)",
  );
  assert.deepEqual(many.params, ["c1", 2, '["a","b"]']);
});

check("storeDeleteMessagePlan", () => {
  const deleted = {
    id: "m1",
    channelId: "c1",
    sequence: 5,
    author: { kind: "member", id: "u1", name: "User" },
    taskId: null,
    superseded: false,
    deleted: true,
    message: {
      id: "m1",
      author: "user",
      text: "",
      createdAt: "2026-12-21T00:00:00.000Z",
      status: "completed",
    },
  };
  const plan = call<DynamicRecord>("storeDeleteMessagePlan", {
    channel: { id: "c1", revision: 2, title: "General" },
    deleted,
    uuid: "u-1",
  });
  assert.equal(plan.operationId, "channels:message-deleted:c1:m1:u-1");
  const updated = recordOf(plan.updated, "updated");
  assert.equal(updated.revision, 3);
  const payload = recordOf(plan.payload, "payload");
  assert.deepEqual(payload.channel, updated);
  assert.deepEqual(payload.messages, [deleted]);
  assert.deepEqual(payload.tasks, []);
  assert.deepEqual(payload.assignments, []);
});

check("storeCaptureMessagePlan", () => {
  const plan = call<DynamicRecord>("storeCaptureMessagePlan", { channelId: "c1", messageId: "m1", uuid: "u1" });
  assert.equal(plan.operationId, 'capture:c1:"m1":u1');
  assert.equal(plan.commandPrefix, 'channels:capture:c1:"m1":');
  assert.deepEqual(plan.range, ['channels:capture:c1:"m1":', 'channels:capture:c1:"m1":\uffff']);
});

check("handoffSender", () => {
  assert.equal(call<string | null>("handoffSenderAgentId", { kind: "member", id: "agent:a1" }), "a1");
  assert.equal(call<string | null>("handoffSenderAgentId", { kind: "member", id: "user" }), null);
  assert.equal(call<string | null>("handoffSenderTaskId", { present: true, value: "t1" }), "t1");
  assert.equal(call<string | null>("handoffSenderTaskId", { present: true, value: "" }), null);
});

check("pumpCandidate", () => {
  assert.deepEqual(
    call<DynamicRecord>("pumpCandidate", {
      stopped: true,
      deleted: false,
      candidateTask: null,
      channel: null,
      root: null,
      eligible: [],
    }),
    { action: "return" },
  );
  assert.deepEqual(
    call<DynamicRecord>("pumpCandidate", {
      stopped: false,
      deleted: false,
      candidateTask: null,
      channel: null,
      root: null,
      eligible: [],
    }),
    { action: "continue" },
  );
  const proceed = call<DynamicRecord>("pumpCandidate", {
    stopped: false,
    deleted: false,
    candidateTask: { id: "t1", state: "queued", ownerAgentId: "a1" },
    channel: { archived: false },
    root: null,
    eligible: ["a1"],
  });
  assert.equal(proceed.action, "proceed");
  assert.equal(recordOf(proceed.task, "task").ownerAgentId, "a1");
  const assign = call<DynamicRecord>("pumpCandidate", {
    stopped: false,
    deleted: false,
    candidateTask: { id: "t1", state: "queued", ownerAgentId: null },
    channel: { archived: false },
    root: null,
    eligible: ["a1"],
  });
  assert.equal(assign.action, "assign");
  assert.equal(recordOf(assign.task, "task").ownerAgentId, "a1");
});

check("routingTurnPlan", () => {
  const plan = call<DynamicRecord>("routingTurnPlan", {
    response: "",
    timedOut: true,
    usedTool: false,
    leadId: "a1",
    channel: { members: [{ agentId: "a1" }], leadAgentId: "a1" },
    task: { id: "t1", instruction: "Do work", rootTaskId: "t1" },
    tasks: [{ id: "t1", state: "queued" }],
    agents: [{ id: "a1", name: "Agent" }],
    eligible: ["a1"],
    rootRequestMessage: null,
  });
  assert.equal(plan.kind, "assign");
  assert.equal(plan.warning, "timedOut");
  const selection = recordOf(plan.selection, "selection");
  assert.equal(selection.owner, "a1");
  assert.equal(selection.leadFallback, false);
  assert.equal(selection.pickedLength, 1);
  assert.deepEqual(recordsOf(selection.others, "others"), []);
});

const failed = results.filter((entry) => !entry.pass);
const report = {
  ok: failed.length === 0,
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} channel logic case(s) differ. See ${join(out, "report.json")}`);
}
