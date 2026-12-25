import assert from "node:assert/strict";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { MailboxStore } from "../src/backend/mailbox-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { savedMailboxRows } from "./mailbox-rows";

const output = resolve(import.meta.dirname, "../.openbot-build/mailbox-delivery-transitions-e2e");
await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "synthetic-"));
const profile = join(root, "profile");
const shared = join(root, "shared");
const db = new OpenBotDatabase(profile);
const mailbox = new MailboxStore(profile, shared, db);
const recipient = "agent-a";
const teammate = "agent-b";
const passed: string[] = [];
const masked = "test with [redacted]";
const reason = "test with Bearer abcdef123456";

async function enqueue(text: string, options: Partial<Parameters<MailboxStore["enqueue"]>[0]> = {}) {
  const receipt = await runCauseEffect(
    mailbox.enqueue({
      text,
      recipientAgentIds: [recipient],
      sender: { kind: "user" },
      ...options,
    }),
  );
  const [delivery] = receipt.deliveries;
  assert.ok(delivery);
  return delivery.id;
}

function context(id: string, store = mailbox) {
  const value = store.getDelivery(id);
  assert.ok(value);
  return value;
}

function expectDelivery(id: string, status: string, turn: string | null, error: string | null = null) {
  const { delivery } = context(id);
  assert.deepEqual([delivery.status, delivery.turnId, delivery.error], [status, turn, error]);
  expectStored(id, status, turn, error);
}

function expectStored(id: string, status: string, turn: string | null, error: string | null = null) {
  const row = db.connection
    .prepare("SELECT status, turn_id, error FROM projection_deliveries WHERE delivery_id=?")
    .get(id);
  assert.ok(row);
  assert.deepEqual([row.status, row.turn_id, row.error], [status, turn, error]);
}

function rejectWrite() {
  db.connection.exec(`CREATE TRIGGER reject_delivery BEFORE UPDATE ON projection_deliveries
    BEGIN SELECT RAISE(ABORT,'reject delivery'); END;`);
}

async function progression() {
  const id = await enqueue("statuses");
  const before = savedMailboxRows(db);
  await runCauseEffect(mailbox.markRunning(id, "ignored"));
  await runCauseEffect(mailbox.markTerminal(id, "completed"));
  await runCauseEffect(mailbox.restoreQueued(id));
  await runCauseEffect(mailbox.requeueFailed(id));
  await runCauseEffect(mailbox.markTerminal(id, "interrupted", reason));
  assert.deepEqual(savedMailboxRows(db), before);
  await runCauseEffect(mailbox.markStarting(id));
  expectDelivery(id, "starting", null);
  await runCauseEffect(mailbox.restoreQueued(id));
  expectDelivery(id, "queued", null);
  await runCauseEffect(mailbox.markStarting(id));
  await runCauseEffect(mailbox.markRunning(id, "turn-🌊"));
  await runCauseEffect(mailbox.restoreQueued(id));
  expectDelivery(id, "running", "turn-🌊");
  await runCauseEffect(mailbox.markTerminal(id, "failed", reason));
  expectDelivery(id, "failed", "turn-🌊", masked);
  await runCauseEffect(mailbox.requeueFailed(id));
  expectDelivery(id, "queued", null);
  await runCauseEffect(mailbox.markStarting(id));
  await runCauseEffect(mailbox.markTerminal(id, "interrupted", reason));
  expectDelivery(id, "interrupted", null, masked);
  await runCauseEffect(mailbox.requeueFailed(id));
  expectDelivery(id, "interrupted", null, masked);
  assert.equal(await runCauseEffect(mailbox.moveSteerToTurn(recipient, "missing")), false);
  await runCauseEffect(mailbox.restoreUnsteered("missing", "turn"));
  assert.equal(await runCauseEffect(mailbox.requeueAfterRestart("missing", true)), false);
  await assert.rejects(runCauseEffect(mailbox.markStarting("missing")), /Unknown delivery: missing/);
  passed.push("Allowed and stale transitions, terminal errors, redaction, missing IDs");
}

async function steering() {
  const id = await enqueue("steering");
  mailbox.beginQueueEdit(recipient, id, "edit");
  await assert.rejects(runCauseEffect(mailbox.markSteering(id, "blocked")), {
    message: sourceText("error.backend.messageBeingEdited"),
  });
  mailbox.finishQueueEdit(recipient, id, "edit");
  await runCauseEffect(mailbox.markSteerFallback(id, "steer-failed"));
  assert.equal(context(id).delivery.steerFallback, "steer-failed");
  const before = savedMailboxRows(db);
  rejectWrite();
  await assert.rejects(runCauseEffect(mailbox.markSteering(id, "old")), {
    message: "Native operation is unavailable.",
  });
  assert.deepEqual(savedMailboxRows(db), before);
  assert.equal(context(id).delivery.steerFallback, "steer-failed");
  db.connection.exec("DROP TRIGGER reject_delivery");
  await runCauseEffect(mailbox.markSteering(id, "old"));
  assert.equal(context(id).delivery.steerFallback, undefined);
  await runCauseEffect(mailbox.restoreUnsteered(id, "wrong"));
  assert.equal(await runCauseEffect(mailbox.moveSteerToTurn(teammate, id)), false);
  expectDelivery(id, "starting", "old");
  assert.equal(await runCauseEffect(mailbox.moveSteerToTurn(recipient, id)), true);
  assert.equal(await runCauseEffect(mailbox.moveSteerToTurn(recipient, id)), false);
  expectDelivery(id, "starting", id);
  await runCauseEffect(mailbox.restoreUnsteered(id, id));
  expectDelivery(id, "queued", null);
  await runCauseEffect(mailbox.markSteerFallback(id, "provider-unsupported"));
  await runCauseEffect(mailbox.markStarting(id));
  assert.equal(context(id).delivery.steerFallback, undefined);
  await runCauseEffect(mailbox.markRunning(id, "ordinary"));
  assert.equal(await runCauseEffect(mailbox.moveSteerToTurn(recipient, id)), false);
  await runCauseEffect(mailbox.markTerminal(id, "completed"));
  await runCauseEffect(mailbox.restoreUnsteered(id, "ordinary"));
  expectDelivery(id, "completed", "ordinary");
  const refused = await enqueue("refused-after-turn-end");
  await runCauseEffect(mailbox.markSteering(refused, "ended"));
  await runCauseEffect(mailbox.markTerminal(refused, "completed"));
  await runCauseEffect(mailbox.restoreUnsteered(refused, "wrong"));
  expectDelivery(refused, "completed", "ended");
  await runCauseEffect(mailbox.restoreUnsteered(refused, "ended"));
  expectDelivery(refused, "queued", null);
  passed.push("Edit lock, steering rollback and retry, stale turn and recipient guards");
}

async function continuations() {
  const id = await enqueue("continuations");
  const continuation = {
    turnId: "one",
    previousTurnIds: ["zero", "one", "zero"],
    workSteps: "texto ñ",
    recapSent: true as const,
  };
  await runCauseEffect(mailbox.markStarting(id));
  await runCauseEffect(mailbox.markRunning(id, "one"));
  await runCauseEffect(mailbox.requeueRefused(id, continuation, true));
  expectDelivery(id, "running", "one");
  await runCauseEffect(mailbox.requeueRefused(id, continuation));
  assert.deepEqual(context(id).resumeAfterUsageLimit, continuation);
  await runCauseEffect(mailbox.markStarting(id));
  await runCauseEffect(mailbox.markRunning(id, "two"));
  const originalTurn = () => mailbox.conversationMessages(recipient).find((message) => message.id === id)?.turnId;
  assert.equal(originalTurn(), "zero");
  await runCauseEffect(mailbox.requeueForPlan(id, "two"));
  expectStored(id, "queued", null);
  const waiting = context(id).delivery;
  assert.deepEqual([waiting.status, waiting.turnId, waiting.error], ["running", "two", null]);
  assert.deepEqual(context(id).planContinuation, { turnIds: ["two"], queued: true });
  await runCauseEffect(mailbox.markStarting(id));
  await runCauseEffect(mailbox.markRunning(id, "three"));
  assert.equal(originalTurn(), "two");
  await runCauseEffect(mailbox.markRunning(id, "two"));
  assert.deepEqual(context(id).planContinuation, { turnIds: ["two", "three"] });
  assert.deepEqual(context(id).resumeAfterUsageLimit, {
    ...continuation,
    previousTurnIds: ["zero", "one", "two", "three"],
  });
  await runCauseEffect(mailbox.markTerminal(id, "completed"));
  await runCauseEffect(mailbox.requeueRefused(id));
  expectDelivery(id, "completed", "two");
  await runCauseEffect(mailbox.requeueRefused(id, undefined, true));
  expectDelivery(id, "queued", null);
  await runCauseEffect(mailbox.markStarting(id));
  await runCauseEffect(mailbox.requeueForPlan(id, "three"));
  assert.deepEqual(await runCauseEffect(mailbox.settlePlanContinuations(recipient)), [id]);
  expectDelivery(id, "completed", "three");
  passed.push("Usage and plan continuations, stable turn IDs, completed retry and settlement");
  return id;
}

async function restart() {
  const request = await enqueue("ask", { sender: { kind: "agent", agentId: teammate } });
  await runCauseEffect(mailbox.markStarting(request));
  const reply = await enqueue("answer", {
    sender: { kind: "agent", agentId: recipient },
    recipientAgentIds: [teammate],
    replyToMessageId: context(request).delivery.messageId,
    expectsReply: false,
  });
  await runCauseEffect(mailbox.markTerminal(request, "failed", reason));
  expectDelivery(request, "completed", null);
  await runCauseEffect(mailbox.markStarting(reply));
  await runCauseEffect(mailbox.markRunning(reply, "reply-turn"));
  assert.equal(await runCauseEffect(mailbox.requeueAfterRestart(reply, true)), false);
  const before = savedMailboxRows(db);
  rejectWrite();
  await assert.rejects(runCauseEffect(mailbox.requeueAfterRestart(reply, false)), {
    message: "Native operation is unavailable.",
  });
  assert.deepEqual(savedMailboxRows(db), before);
  assert.equal(context(reply).restartedResult, undefined);
  expectDelivery(reply, "running", "reply-turn");
  db.connection.exec("DROP TRIGGER reject_delivery");
  assert.equal(await runCauseEffect(mailbox.requeueAfterRestart(reply, false)), true);
  expectDelivery(reply, "queued", null);
  assert.equal(context(reply).restartedTurnId, "reply-turn");
  await runCauseEffect(mailbox.markStarting(reply));
  assert.equal(await runCauseEffect(mailbox.requeueAfterRestart(reply, false)), false);
  await runCauseEffect(mailbox.markTerminal(reply, "completed"));
  const routine = await enqueue("routine", {
    sender: {
      kind: "routine",
      routineId: "routine",
      runId: "run",
      routineName: "R",
      scheduledFor: "2026-12-01T00:00:00.000Z",
    },
  });
  await runCauseEffect(mailbox.markStarting(routine));
  assert.equal(await runCauseEffect(mailbox.requeueAfterRestart(routine, false)), false);
  assert.equal(await runCauseEffect(mailbox.requeueAfterRestart(routine, true)), true);
  expectDelivery(routine, "queued", null);
  assert.equal(context(routine).restartedResult, true);
  assert.equal(context(routine).restartedTurnId, undefined);
  passed.push("Answered request, restart scope, failed write rollback, one retry and routine restart");
  return reply;
}

async function exercise() {
  try {
    await runCauseEffect(mailbox.initialize());
    await progression();
    await steering();
    const continued = await continuations();
    const reply = await restart();
    assert.deepEqual(db.connection.prepare("PRAGMA foreign_key_check").all(), []);
    assert.equal(db.connection.prepare("PRAGMA integrity_check").get()?.integrity_check, "ok");
    return { continued, reply };
  } finally {
    db.close();
  }
}

const { continued, reply } = await exercise();
const reopened = new OpenBotDatabase(profile);
try {
  const saved = new MailboxStore(profile, shared, reopened);
  await runCauseEffect(saved.initialize());
  assert.equal(context(reply, saved).restartedTurnId, "reply-turn");
  assert.deepEqual(context(continued, saved).planContinuation, { turnIds: ["two", "three"] });
  assert.deepEqual(context(continued, saved).resumeAfterUsageLimit?.previousTurnIds, ["zero", "one", "two", "three"]);
  assert.equal(saved.conversationMessages(recipient).find((message) => message.id === continued)?.turnId, "two");
  passed.push("Database integrity and restart markers after reopen");
  const result = { ok: true, passed };
  await writeFile(join(output, "report.json"), JSON.stringify(result, null, 2));
  process.stdout.write(`${JSON.stringify(result)}\n`);
} finally {
  reopened.close();
}
