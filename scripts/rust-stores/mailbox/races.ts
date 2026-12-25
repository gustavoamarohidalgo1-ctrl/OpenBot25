import { randomUUID } from "node:crypto";
import type { Effect } from "effect";
import { type MailboxStore, QUEUE_EDIT_HOLD_MS } from "../../../src/backend/mailbox-store";
import { later } from "./clock";
import { agent, type EnqueueInput, type Part, Session, USER } from "./session";

export const races: Part = async (context) => {
  await twoSends(context);
  await savedDuringChange(context);
  await savedDuringOldEdit(context);
  await sentDuringChange(context);
  await committedDuringChange(context);
  await removedDuringChange(context);
};

type Change = (s: Session, id: string) => unknown;

const CHANGES: Readonly<Record<string, Change>> = {
  nothing: () => undefined,
  restore: (s) => s.mailbox.restorePersistedState(),
  "delete agent": (s) => s.run(s.mailbox.deleteAgentData("alpha")),
  "send another": (s) => s.run(s.mailbox.enqueue(s.input("another"))),
  react: (s, id) => s.run(s.mailbox.setReaction("alpha", id, USER, "👍")),
};

async function answerOf(run: () => unknown): Promise<string> {
  try {
    const value = await run();
    return typeof value === "string" ? value : "done";
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

function waitForNextMillisecond(): void {
  const now = Date.now();
  while (Date.now() === now);
}

const during = <Value>(
  s: Session,
  label: string,
  effect: (mailbox: MailboxStore) => Effect.Effect<Value, { readonly cause: unknown }>,
  change: () => unknown,
) =>
  s.act(
    label,
    async () => {
      const first = answerOf(() => s.run(effect(s.mailbox)));
      waitForNextMillisecond();
      const second = answerOf(change);
      return { first: await first, second: await second };
    },
    "full",
  );

async function twoSends(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "two-sends");
  await s.open("none");
  const twice = async (label: string, input: Partial<EnqueueInput>) => {
    await s.act(
      `two sends ${label}`,
      async () => {
        const finished: string[] = [];
        const send = async () => {
          const receipt = await s.run(s.mailbox.enqueue(s.input(label, input)));
          finished.push(receipt.messageId);
          s.learn(`${label} ${finished.length}`, receipt, input);
        };
        const first = send();
        waitForNextMillisecond();
        await Promise.all([first, send()]);
        return { finished, key: s.mailbox.receiptForKey(input.idempotencyKey ?? "") };
      },
      "full",
    );
    await s.tree(`two sends ${label}`);
  };
  await twice("without files", { idempotencyKey: "plain" });
  await twice("with files", { idempotencyKey: "files", sourcePaths: [s.source("a.txt")] });
  await s.reopen();
  await s.send("third", { idempotencyKey: "files" });
  s.close();
}

async function savedDuringChange(context: Parameters<Part>[0]): Promise<void> {
  for (const [label, change] of Object.entries(CHANGES))
    for (const editId of label === "nothing" || label === "restore" ? [undefined, "edit-1"] : [undefined]) {
      const s = new Session(context, `save during ${label} ${editId}`);
      await s.open("none");
      await s.send("saved", {}, "none");
      const id = s.delivery("saved");
      const draft = await s.draft("new.txt");
      if (editId) await s.act("begin", () => s.mailbox.beginQueueEdit("alpha", id, editId));
      await during(
        s,
        "save",
        (mailbox) => mailbox.updateQueuedMessage("alpha", id, "New", [], [draft], editId, { id: "m", name: "Zoë" }),
        () => change(s, id),
      );
      await s.tree("save");
      await s.act("save again", () => s.run(s.mailbox.updateQueuedMessage("alpha", id, "Newer", [], [])), "full");
      await s.reopen();
      s.close();
    }
}

async function savedDuringOldEdit(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "save during old edit");
  await s.open("none");
  await s.send("saved", {}, "none");
  const id = s.delivery("saved");
  const draft = await s.draft("new.txt");
  s.mailbox.beginQueueEdit("alpha", id, "edit-1");
  await later(QUEUE_EDIT_HOLD_MS + 60_000, async () => {
    await during(
      s,
      "save",
      (mailbox) => mailbox.updateQueuedMessage("alpha", id, "New", [], [draft], "edit-1"),
      () => s.run(s.mailbox.markStarting(id)),
    );
  });
  await s.reopen();
  s.close();
}

async function sentDuringChange(context: Parameters<Part>[0]): Promise<void> {
  for (const [label, change] of Object.entries(CHANGES)) {
    const s = new Session(context, `send during ${label}`);
    await s.open("none");
    await s.send("first", {}, "none");
    const draft = await s.draft("new.txt");
    await during(
      s,
      "send",
      (mailbox) =>
        mailbox.enqueue(
          s.input("late", { draftIds: [draft], recipientAgentIds: ["alpha", "beta"], idempotencyKey: "late" }),
        ),
      () => change(s, s.delivery("first")),
    );
    await s.tree("send");
    await s.step("receipt", () => {
      const receipt = s.mailbox.receiptForKey("late");
      if (receipt) s.learn("late", receipt);
      return receipt;
    });
    await s.send("after", {}, "full");
    await s.reopen();
    s.close();
  }
}

async function committedDuringChange(context: Parameters<Part>[0]): Promise<void> {
  for (const [label, change] of Object.entries(CHANGES)) {
    const s = new Session(context, `commit during ${label}`);
    s.channels.add("channel-1");
    await s.open("none");
    await s.send("first", {}, "none");
    const draft = await s.draft("new.txt");
    const messageId = randomUUID();
    s.messages.set("copy", messageId);
    await during(
      s,
      "commit",
      (mailbox) =>
        mailbox.commitChannelAttachments({ channelId: "channel-1", messageId, text: "Copy", draftIds: [draft] }),
      () => change(s, s.delivery("first")),
    );
    await s.tree("commit");
    await s.send("after");
    await s.reopen();
    s.close();
  }
}

async function removedDuringChange(context: Parameters<Part>[0]): Promise<void> {
  const removals: Readonly<
    Record<
      string,
      (mailbox: MailboxStore, s: Session, file: string) => Effect.Effect<unknown, { readonly cause: unknown }>
    >
  > = {
    task: (mailbox) => mailbox.deleteTaskMessages("alpha", "task-1"),
    shown: (mailbox, s) => mailbox.deleteShownMessage("alpha", s.delivery("done")),
    file: (mailbox, _s, file) => mailbox.deleteStoredFile(file),
  };
  const changes: Readonly<Record<string, Change>> = {
    requeue: (s) => s.run(s.mailbox.requeueFailed(s.delivery("done"))),
    answer: (s) =>
      s.run(
        s.mailbox.enqueue(
          s.input("answer", {
            sender: agent("beta"),
            taskId: "task-1",
            replyToMessageId: s.message("done"),
            expectsReply: false,
          }),
        ),
      ),
    restore: CHANGES.restore ?? (() => undefined),
    "delete agent": CHANGES["delete agent"] ?? (() => undefined),
    react: (s) => s.run(s.mailbox.setReaction("alpha", s.message("done"), USER, "👍")),
  };
  for (const [kind, remove] of Object.entries(removals))
    for (const [label, change] of Object.entries(changes)) {
      const s = new Session(context, `remove ${kind} during ${label}`);
      await s.open("none");
      await s.send("done", { taskId: "task-1", draftIds: [await s.draft("done.txt")] }, "none");
      await s.finish("done", "alpha-1", "alpha", "failed", "No");
      const [file] = s.mailbox.getDelivery(s.delivery("done"))?.managedAttachments ?? [];
      await during(
        s,
        "remove",
        (mailbox) => remove(mailbox, s, file?.id ?? ""),
        () => change(s, s.message("done")),
      );
      await s.tree("remove");
      await s.send("after");
      s.close();
    }
}
