import { randomUUID } from "node:crypto";
import { writeFileSync } from "node:fs";
import type { Effect } from "effect";
import type { MailboxStore } from "../../../src/backend/mailbox-store";
import { agent, type Part, PNG, routine, Session, USER } from "./session";

type Action = "INSERT" | "UPDATE" | "DELETE";

const RESUME = { turnId: "alpha-1", workSteps: "Step", previousTurnIds: [] };

export const failures: Part = async (context) => {
  await failedWrites(context);
  await openTransactions(context);
  await failedFileDeletions(context);
};

async function failedWrites(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "failed-writes");
  await s.open("none");
  const drafts = [await s.draft("one.txt"), await s.draft("two.txt"), await s.draft("three.txt")];
  const voice = await s.draft("voice.wav", "RIFF", "audio/wav", { voiceRecording: true });
  await s.send("file", { draftIds: [await s.draft("sent.txt")], idempotencyKey: "file" }, "none");
  await s.send("task", { taskId: "task-1", sender: agent("beta"), idempotencyKey: "task" }, "none");
  await s.send("plain", { idempotencyKey: "plain" }, "none");
  await s.send("routine", { sender: routine("run-1"), idempotencyKey: "routine" }, "none");
  await s.send("limited", { idempotencyKey: "limited" }, "none");
  await s.send("planned", { idempotencyKey: "planned" }, "none");
  await s.send("done", { taskId: "task-2", idempotencyKey: "done" }, "none");
  await s.send("edited", { idempotencyKey: "edited" }, "none");
  await s.start("routine", "alpha-1");
  await s.start("limited", "alpha-1");
  await s.effect("limit", (mailbox) => mailbox.requeueRefused(s.delivery("limited"), RESUME), "none");
  await s.start("planned", "alpha-2");
  await s.effect("plan", (mailbox) => mailbox.requeueForPlan(s.delivery("planned"), "alpha-2"), "none");
  await s.finish("done", "alpha-3");
  await s.act("begin edit", () => s.mailbox.beginQueueEdit("alpha", s.delivery("edited"), "edit-1"), "none");
  await s.act("retain edit", () =>
    s.mailbox.retainQueueEditAttachments("alpha", s.delivery("edited"), "edit-1", drafts.slice(2)),
  );
  await s.effect("react", (mailbox) => mailbox.setReaction("alpha", s.message("plain"), USER, "👍"), "none");
  const made = s.keepFiles([
    await s.effect("generate", (mailbox) =>
      mailbox.storeGeneratedAttachment({ bytes: PNG, name: "made.png", ownerAgentId: "alpha" }),
    ),
  ]);
  const staged = s.keepFiles([
    await s.effect("stage", (mailbox) =>
      mailbox.stageGeneratedBytes({ bytes: PNG, name: "staged.png", mimeType: "image/png" }),
    ),
  ]);
  await s.look("before");
  await s.tree("before");

  const attempt = async (label: string, table: string, action: Action, run: () => unknown) => {
    s.reject(table, action);
    await s.act(`rejected ${label}`, run, "full");
    await s.tree(`rejected ${label}`);
    s.accept();
  };
  const effect =
    <Value>(change: (mailbox: MailboxStore) => Effect.Effect<Value, { readonly cause: unknown }>) =>
    () =>
      s.run(change(s.mailbox));
  const events = "orchestration_events";
  const deliveries = "projection_deliveries";
  const messages = "projection_mailbox_messages";
  const attachments = "projection_attachments";
  const send = effect((mailbox) =>
    mailbox.enqueue(
      s.input("failing", {
        draftIds: drafts.slice(0, 1),
        voiceRecordingDraftId: voice,
        sourcePaths: [s.source("extra.txt")],
        idempotencyKey: "failing:1:2",
        recipientAgentIds: ["alpha", "beta"],
      }),
    ),
  );
  await attempt("send by event", events, "INSERT", send);
  await attempt("send by message", messages, "INSERT", send);
  await attempt("send by delivery", deliveries, "INSERT", send);
  await attempt("send by attachment", attachments, "INSERT", send);
  await attempt("send by key", "projection_mailbox_idempotency", "INSERT", send);
  await attempt("send by receipt", "orchestration_command_receipts", "INSERT", send);
  await s.act("send after the failures", send, "full");
  await s.tree("send after the failures");
  await attempt(
    "prepare",
    attachments,
    "INSERT",
    effect((mailbox) => mailbox.prepareAttachments([s.source("late.txt")])),
  );
  await attempt(
    "discard",
    attachments,
    "DELETE",
    effect((mailbox) => mailbox.discardDraft(drafts[1] ?? "")),
  );
  await attempt(
    "generate",
    events,
    "INSERT",
    effect((mailbox) => mailbox.storeGeneratedAttachment({ bytes: PNG })),
  );
  await attempt("persist staged", attachments, "INSERT", () =>
    s.mailbox.persistGeneratedAttachmentsWith(staged, "attachment.kept", () => "written"),
  );
  await attempt(
    "reaction",
    "projection_reactions",
    "INSERT",
    effect((mailbox) => mailbox.setReaction("alpha", s.message("plain"), agent("beta"), "🎉")),
  );
  await attempt(
    "reaction change",
    events,
    "INSERT",
    effect((mailbox) => mailbox.setReaction("alpha", s.message("plain"), USER, null)),
  );
  await attempt(
    "start",
    deliveries,
    "UPDATE",
    effect((mailbox) => mailbox.markStarting(s.delivery("plain"))),
  );
  await attempt(
    "steer",
    events,
    "INSERT",
    effect((mailbox) => mailbox.markSteering(s.delivery("plain"), "alpha-4")),
  );
  await attempt(
    "fail",
    events,
    "INSERT",
    effect((mailbox) => mailbox.markTerminal(s.delivery("routine"), "failed", "No")),
  );
  await attempt(
    "restart",
    events,
    "INSERT",
    effect((mailbox) => mailbox.requeueAfterRestart(s.delivery("routine"), true)),
  );
  await attempt(
    "cancel",
    events,
    "INSERT",
    effect((mailbox) => mailbox.cancel("alpha", s.delivery("edited"))),
  );
  await attempt(
    "cancel plain",
    deliveries,
    "UPDATE",
    effect((mailbox) => mailbox.cancel("alpha", s.delivery("plain"))),
  );
  await attempt("begin edit", deliveries, "UPDATE", () =>
    s.mailbox.beginQueueEdit("alpha", s.delivery("plain"), "edit-2"),
  );
  await attempt("finish edit", events, "INSERT", () =>
    s.mailbox.finishQueueEdit("alpha", s.delivery("edited"), "edit-1"),
  );
  await attempt("retain", attachments, "UPDATE", () =>
    s.mailbox.retainQueueEditAttachments("alpha", s.delivery("edited"), "edit-1", drafts.slice(1, 2)),
  );
  await attempt(
    "save edit",
    messages,
    "UPDATE",
    effect((mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery("edited"), "Changed", [], drafts.slice(1), "edit-1", {
        id: "member-1",
        name: "Zoë",
      }),
    ),
  );
  await attempt(
    "save edit by event",
    events,
    "INSERT",
    effect((mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery("edited"), "Changed", [], drafts.slice(2), "edit-1"),
    ),
  );
  await attempt(
    "reorder",
    events,
    "INSERT",
    effect((mailbox) => mailbox.reorderQueue("alpha", mailbox.queuedDeliveryIds("alpha").reverse())),
  );
  await attempt(
    "recaps",
    events,
    "INSERT",
    effect((mailbox) =>
      mailbox.markContinuationRecapsSent("alpha", new Map([[RESUME.turnId, RESUME.workSteps]]), null),
    ),
  );
  await attempt(
    "settle",
    events,
    "INSERT",
    effect((mailbox) => mailbox.settlePlanContinuations("alpha")),
  );
  await attempt(
    "move",
    messages,
    "UPDATE",
    effect((mailbox) => mailbox.moveToTask("alpha", s.delivery("plain"), "task-3")),
  );
  await attempt(
    "return answers",
    events,
    "INSERT",
    effect((mailbox) => mailbox.returnTaskAnswers("alpha", "task-1")),
  );
  await attempt(
    "delete task",
    messages,
    "DELETE",
    effect((mailbox) => mailbox.deleteTaskMessages("alpha", "task-2")),
  );
  await attempt(
    "delete shown",
    deliveries,
    "DELETE",
    effect((mailbox) => mailbox.deleteShownMessage("alpha", s.delivery("done"))),
  );
  await attempt(
    "delete file",
    "file_deletion_outbox",
    "INSERT",
    effect((mailbox) => mailbox.deleteStoredFile(made[0] ?? "")),
  );
  await attempt(
    "delete agent",
    events,
    "INSERT",
    effect((mailbox) => mailbox.deleteAgentData("alpha")),
  );
  const commit = effect((mailbox) =>
    mailbox.commitChannelAttachments({
      channelId: "channel-1",
      messageId: randomUUID(),
      text: "Copy",
      draftIds: drafts.slice(1, 2),
    }),
  );
  await attempt("commit", events, "INSERT", async () => ({ text: (await commit()).text }));
  let committed: Awaited<ReturnType<typeof commit>> | undefined;
  await s.act("commit", async () => {
    committed = await commit();
    s.messages.set("copy", s.mailbox.listStoredFiles().at(-1)?.messageId ?? "");
    return committed.attachments;
  });
  await attempt("revert", messages, "DELETE", async () => {
    if (committed) await s.run(committed.revert);
  });
  await s.act("revert", async () => {
    if (committed) await s.run(committed.revert);
  });
  await s.send("after everything", { idempotencyKey: "after" }, "full");
  await s.reopen();
  await s.tree("reopened");
  s.close();
}

async function openTransactions(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "transactions");
  await s.open("none");
  const sql = (label: string, text: string) => s.step(label, () => s.database.connection.exec(text) === undefined);
  await s.send("before", { idempotencyKey: "before" });
  await s.send("beta before", { recipientAgentIds: ["beta"] });
  await s.look("before");
  await sql("begin", "BEGIN IMMEDIATE");
  await s.send("inside", { idempotencyKey: "inside", taskId: "task-1" });
  await s.start("before", "alpha-1");
  await s.effect("react inside", (mailbox) => mailbox.setReaction("alpha", s.message("before"), USER, "👍"), "full");
  await sql("commit", "COMMIT");
  await s.look("committed");
  await s.effect("complete", (mailbox) => mailbox.markTerminal(s.delivery("before"), "completed"), "full");
  await sql("begin again", "BEGIN IMMEDIATE");
  await s.send("lost", { idempotencyKey: "lost" });
  await s.effect("cancel inside", (mailbox) => mailbox.cancel("alpha", s.delivery("inside")));
  await s.act("forget key inside", () => s.mailbox.forgetIdempotencyKey("inside"));
  await sql("savepoint", "SAVEPOINT middle");
  await s.send("lost in savepoint");
  await sql("rollback to savepoint", "ROLLBACK TO middle; RELEASE middle");
  await s.act("restore in transaction", () => s.mailbox.restorePersistedState(), "full");
  await sql("rollback", "ROLLBACK");
  await s.look("rolled back");
  await s.act("restore", () => s.mailbox.restorePersistedState(), "full");
  await s.send("after rollback", { idempotencyKey: "lost" }, "full");
  await s.act("restore again", () => s.mailbox.restorePersistedState());
  const [draft] = [await s.draft("inside.txt")];
  await sql("begin with file", "BEGIN IMMEDIATE");
  await s.send("file inside", { draftIds: [draft] });
  await s.step("generated inside", () =>
    s.mailbox.persistGeneratedAttachmentsWith([], "attachment.kept", () => s.mailbox.savedStateGeneration()),
  );
  await sql("rollback with file", "ROLLBACK");
  await s.act("restore with file", () => s.mailbox.restorePersistedState(), "full");
  await s.tree("restore with file");
  await s.reopen();
  s.close();
}

async function failedFileDeletions(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "outbox");
  await s.open("none");
  const add = (id: string, path: string) =>
    s.database.connection
      .prepare("INSERT INTO file_deletion_outbox (id, path, reason, created_at) VALUES (?, ?, 'test', ?)")
      .run(id, path, `2026-03-04T05:06:0${id}.000Z`);
  const stale = s.source("stale.txt");
  writeFileSync(`${s.folder}/file`, "file");
  await s.act("pending", () => {
    add("1", stale);
    add("2", `${s.folder}/bad\u0000path`);
    add("3", `${s.folder}/nothing`);
  });
  await s.send("no drain");
  await s.finish("no drain", "alpha-1");
  await s.effect("drain", (mailbox) => mailbox.deleteShownMessage("alpha", s.delivery("no drain")));
  await s.step("still pending", () => s.database.pendingFileDeletions());
  await s.step("fail by hand", () => s.database.failFileDeletion("2", `é${"x".repeat(3_000)}`));
  await s.rows("failed by hand");
  await s.step("complete by hand", () => s.database.completeFileDeletion("2"));
  s.database.connection.exec(
    "CREATE TRIGGER keep_outbox BEFORE DELETE ON file_deletion_outbox BEGIN SELECT RAISE(ABORT, 'keep outbox'); END",
  );
  await s.reopen("reopen with refused outbox", () => add("4", s.source("later.txt")));
  await s.step("refused outbox", () => s.database.pendingFileDeletions());
  await s.reopen("reopen", () => s.database.connection.exec("DROP TRIGGER keep_outbox"));
  await s.step("drained at open", () => s.database.pendingFileDeletions());
  s.close();
}
