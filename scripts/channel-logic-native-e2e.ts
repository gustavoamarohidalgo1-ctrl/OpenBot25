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
  "withoutFolders",
  "terminalAndActive",
  "resultIds",
  "contextResetMarker",
  "historyOffsets",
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
  call<boolean>("terminal", { state: "queued" });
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

check("withoutFolders", () => {
  const channel = call<DynamicRecord>("withoutFolders", {
    channel: { id: "c1", title: "General", folders: ["/tmp/a"] },
  });
  assert.equal(channel.id, "c1");
  assert.equal(channel.title, "General");
  assert.equal("folders" in channel, false);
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
