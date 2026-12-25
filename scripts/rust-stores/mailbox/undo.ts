import type { Effect } from "effect";
import type { MailboxStore } from "../../../src/backend/mailbox-store";
import { agent, type Part, PNG, Session, USER } from "./session";

type Run = (mailbox: MailboxStore) => unknown;

const MEMBER = { id: "member-1", name: "Zoë" };

export const undo: Part = async (context) => {
  await edited(context);
  await others(context);
};

function attempts(s: Session) {
  let round = 0;
  const failed = async (label: string, run: Run) => {
    s.reject("orchestration_events", "INSERT");
    await s.act(`failed ${label}`, () => run(s.mailbox), "full");
    s.accept();
    round += 1;
    await s.send(`next ${round} after ${label}`);
  };
  const effect =
    <Value>(change: (mailbox: MailboxStore) => Effect.Effect<Value, { readonly cause: unknown }>): Run =>
    (mailbox) =>
      s.run(change(mailbox));
  return { failed, effect };
}

async function edited(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "undo-edits");
  await s.open("none");
  const { failed, effect } = attempts(s);
  await s.send("a", {}, "none");
  await s.send("b", { senderMember: MEMBER, draftIds: [await s.draft("old.txt")] }, "none");
  const [a, b] = [s.delivery("a"), s.delivery("b")];
  const keep = { preserveOnRestart: true };
  const drafts = [
    await s.draft("plain.txt"),
    await s.draft("kept.txt", "kept", "text/plain", keep),
    await s.draft("free.txt"),
  ];
  const [plain = "", kept = "", free = ""] = drafts;
  const begin =
    (id: string, editId: string): Run =>
    (mailbox) =>
      mailbox.beginQueueEdit("alpha", id, editId);
  const retain =
    (id: string, editId: string, ids: string[]): Run =>
    (mailbox) =>
      mailbox.retainQueueEditAttachments("alpha", id, editId, ids);
  const finish =
    (id: string, editId: string): Run =>
    (mailbox) =>
      mailbox.finishQueueEdit("alpha", id, editId);
  const cancel = (id: string): Run => effect((mailbox) => mailbox.cancel("alpha", id));
  const save = (id: string, text: string, ids: string[], editId?: string, sender?: typeof MEMBER): Run =>
    effect((mailbox) => mailbox.updateQueuedMessage("alpha", id, text, [], ids, editId, sender));
  const good = (label: string, run: Run) => s.act(label, () => run(s.mailbox));

  await failed("first begin", begin(a, "edit-1"));
  await good("begin", begin(a, "edit-1"));
  await failed("begin again", begin(a, "edit-1"));
  await failed("retain", retain(a, "edit-1", [plain, kept]));
  await good("retain", retain(a, "edit-1", [plain, kept]));
  await failed("retain again", retain(a, "edit-1", [kept, plain]));
  await failed("finish", finish(a, "edit-1"));
  await failed("cancel in edit", cancel(a));
  await failed("save in edit", save(a, "Lost", [plain], "edit-1", MEMBER));
  await good("fallback", (mailbox) => s.run(mailbox.markSteerFallback(a, "steer-failed")));
  await failed("finish with fallback", finish(a, "edit-1"));
  await good("finish", finish(a, "edit-1"));
  await good("begin second", begin(a, "edit-2"));
  await good("fallback second", (mailbox) => s.run(mailbox.markSteerFallback(a, "steer-failed")));
  await good("retain second", retain(a, "edit-2", [kept, free]));
  await failed("save after an outcome", save(a, "Lost again", [free], "edit-2"));
  await failed("finish after an outcome", finish(a, "edit-2"));
  await failed("cancel after an outcome", cancel(a));
  await good("save second", save(a, "Saved", [free], "edit-2", MEMBER));
  await failed("cancel after a save", cancel(a));

  await failed("save without edit", save(b, "Lost", [plain]));
  await failed("save of another person", save(b, "Lost", [], undefined, { id: "member-2", name: "José" }));
  await failed("save without files", save(b, "Lost", []));
  await good("save without edit", save(b, "Saved", [plain]));
  await good("cancel", cancel(b));
  await s.tree("end");
  await s.reopen();
  await s.tree("reopened");
  s.close();
}

async function others(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "undo-others");
  s.channels.add("channel-1");
  await s.open("none");
  const { failed, effect } = attempts(s);
  const drafts = [await s.draft("one.txt"), await s.draft("two.txt"), await s.draft("three.txt")];
  await s.send("a", { idempotencyKey: "a" }, "none");
  await s.send("b", { idempotencyKey: "b" }, "none");
  await s.send("running", { idempotencyKey: "running" }, "none");
  await s.send("task", { taskId: "task-1", idempotencyKey: "task:alpha-0:0" }, "none");
  await s.send("task answer", {
    taskId: "task-1",
    sender: agent("beta"),
    replyToMessageId: s.message("task"),
    expectsReply: false,
  });
  await s.start("running", "alpha-1");
  await s.effect("fallback", (mailbox) => mailbox.markSteerFallback(s.delivery("a"), "steer-failed"));
  const [a, b, running] = [s.delivery("a"), s.delivery("b"), s.delivery("running")];
  await failed(
    "start",
    effect((mailbox) => mailbox.markStarting(a)),
  );
  await failed(
    "run",
    effect((mailbox) => mailbox.markRunning(b, "alpha-2")),
  );
  await failed(
    "steer",
    effect((mailbox) => mailbox.markSteering(b, "alpha-1")),
  );
  await failed(
    "fallback",
    effect((mailbox) => mailbox.markSteerFallback(b, "steer-failed")),
  );
  await failed(
    "complete",
    effect((mailbox) => mailbox.markTerminal(running, "completed")),
  );
  await failed(
    "interrupt",
    effect((mailbox) => mailbox.markTerminal(running, "interrupted", "Stop")),
  );
  await failed(
    "recover",
    effect((mailbox) => mailbox.markTerminal(running, "interrupted", "Lost")),
  );
  await failed(
    "restore",
    effect((mailbox) => mailbox.restoreQueued(running)),
  );
  await failed(
    "refuse",
    effect((mailbox) => mailbox.requeueRefused(running, { turnId: "alpha-1", workSteps: "Step", previousTurnIds: [] })),
  );
  await failed(
    "plan",
    effect((mailbox) => mailbox.requeueForPlan(running, "alpha-1")),
  );
  await failed(
    "reorder",
    effect((mailbox) => mailbox.reorderQueue("alpha", mailbox.queuedDeliveryIds("alpha").reverse())),
  );
  await failed(
    "move",
    effect((mailbox) => mailbox.moveToTask("alpha", b, "task-1")),
  );
  await failed(
    "return answers",
    effect((mailbox) => mailbox.returnTaskAnswers("alpha", "task-1")),
  );
  await failed(
    "react",
    effect((mailbox) => mailbox.setReaction("alpha", a, USER, "👍")),
  );
  await s.effect("react", (mailbox) => mailbox.setReaction("alpha", a, USER, "👍"));
  await failed(
    "react again",
    effect((mailbox) => mailbox.setReaction("alpha", a, USER, "🎉")),
  );
  await failed(
    "clear reaction",
    effect((mailbox) => mailbox.setReaction("alpha", a, USER, null)),
  );
  await failed(
    "discard",
    effect((mailbox) => mailbox.discardDraft(drafts[0] ?? "")),
  );
  await failed(
    "prepare",
    effect((mailbox) => mailbox.prepareAttachments([s.source("late.txt")])),
  );
  await failed(
    "generate",
    effect((mailbox) => mailbox.storeGeneratedAttachment({ bytes: PNG })),
  );
  await failed(
    "send",
    effect((mailbox) => mailbox.enqueue(s.input("lost", { draftIds: drafts.slice(0, 2), idempotencyKey: "lost" }))),
  );
  await failed(
    "commit",
    effect((mailbox) =>
      mailbox.commitChannelAttachments({
        channelId: "channel-1",
        messageId: "00000000-0000-4000-8000-000000000001",
        text: "Copy",
        draftIds: drafts.slice(1, 3),
      }),
    ),
  );
  await s.effect("commit", (mailbox) => mailbox.markTerminal(running, "completed"));
  await failed(
    "delete shown",
    effect((mailbox) => mailbox.deleteShownMessage("alpha", running)),
  );
  await failed(
    "delete agent",
    effect((mailbox) => mailbox.deleteAgentData("alpha")),
  );
  await failed("forget key", (mailbox) => mailbox.forgetIdempotencyKey("a"));
  await s.tree("end");
  await s.reopen();
  s.close();
}
