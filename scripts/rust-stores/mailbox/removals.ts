import { randomUUID } from "node:crypto";
import { agent, type Part, PNG, Session, USER } from "./session";

export const removals: Part = async (context) => {
  const s = new Session(context, "removals");
  s.agents.push("gamma");
  await s.open("none");
  await personal(s);
  await tasks(s);
  await channels(s);
  await owners(s);
  await s.reopen();
  await s.tree("end");
  s.close();
};

async function personal(s: Session): Promise<void> {
  const file = await s.draft("shared.txt");
  await s.send("both", { recipientAgentIds: ["alpha", "beta"], draftIds: [file], idempotencyKey: "both" });
  await s.effect("delete busy", (mailbox) => mailbox.deleteShownMessages("alpha", [s.delivery("both")]));
  await s.effect("delete unknown", (mailbox) => mailbox.deleteShownMessage("alpha", "unknown"));
  await s.finish("both", "alpha-1");
  await s.effect("delete message with busy teammate", (mailbox) =>
    mailbox.deleteShownMessage("alpha", s.message("both")),
  );
  await s.finish("both", "beta-1", "beta");
  await s.effect("react", (mailbox) => mailbox.setReaction("alpha", s.delivery("both"), USER, "👍"));
  await s.effect("react beta", (mailbox) => mailbox.setReaction("beta", s.message("both"), agent("alpha"), "🎉"));
  await s.effect("react provider", (mailbox) => mailbox.setReaction("alpha", "provider-1", USER, "👍"));
  await s.effect(
    "delete reaction only",
    (mailbox) => mailbox.deleteShownMessages("alpha", ["provider-1", "other"]),
    "full",
  );
  await s.effect("delete for alpha", (mailbox) =>
    mailbox.deleteShownMessages("alpha", [s.delivery("both"), s.delivery("both")]),
  );
  await s.look("deleted for alpha");
  await s.tree("kept for beta");
  await s.effect("delete for beta", (mailbox) =>
    mailbox.deleteShownMessages("beta", [s.delivery("both", "beta")], "mailbox:own-prefix"),
  );
  await s.look("deleted for beta");
  await s.tree("deleted for beta");
  await s.effect("delete nothing", (mailbox) => mailbox.deleteShownMessages("alpha", []));
}

async function tasks(s: Session): Promise<void> {
  const remove = (label: string, agentId: string, taskId: string) =>
    s.effect(`delete task ${label}`, (mailbox) => mailbox.deleteTaskMessages(agentId, taskId));
  await s.send("task one", { taskId: "task-1", draftIds: [await s.draft("task.txt")], idempotencyKey: "task:1:2" });
  await s.send("task answer", {
    taskId: "task-1",
    sender: agent("beta"),
    replyToMessageId: s.message("task one"),
    expectsReply: false,
  });
  await s.send("task out", { sender: agent("alpha"), senderTaskId: "task-1", recipientAgentIds: ["beta"] });
  await s.send("other agent", { taskId: "task-2", recipientAgentIds: ["beta"] });
  await remove("active", "alpha", "task-1");
  await s.finish("task one", "alpha-2");
  await s.finish("task answer", "alpha-2");
  await s.finish("task out", "beta-2", "beta");
  await s.effect("react task", (mailbox) => mailbox.setReaction("alpha", s.message("task one"), USER, "👍"));
  await remove("unknown", "alpha", "none");
  await remove("done", "alpha", "task-1");
  await s.look("task deleted");
  await s.tree("task deleted");
  await s.finish("other agent", "beta-3", "beta");
  await remove("of other agent", "alpha", "task-2");
}

async function channels(s: Session): Promise<void> {
  const commit = async (
    alias: string,
    input: { text?: string; draftIds?: string[]; sourcePaths?: string[]; refuse?: string },
  ) => {
    const messageId = randomUUID();
    s.messages.set(alias, messageId);
    const { text = `Text ${alias}`, draftIds = [], sourcePaths, refuse } = input;
    const committed = await s.act(`commit ${alias}`, async () => {
      const saved = await s.run(
        s.mailbox.commitChannelAttachments({
          channelId: "channel-1",
          messageId,
          text,
          draftIds,
          ...(sourcePaths ? { sourcePaths, sender: agent("beta") } : {}),
          ...(refuse ? { assertOpen: () => raise(refuse) } : {}),
        }),
      );
      return { text: saved.text, attachments: saved.attachments, saved: () => saved };
    });
    return committed?.saved();
  };
  s.channels.add("channel-1");
  const [one, two] = [await s.draft("one.txt"), await s.draft("pic.png", PNG, "image/png")];
  await commit("copy refused", { draftIds: [one], refuse: "The channel is closed é." });
  await commit("copy twice", { draftIds: [one, one] });
  await commit("copy gone", { draftIds: ["gone"] });
  await commit("copy eleven", { sourcePaths: Array.from({ length: 11 }, () => "/none") });
  await commit("copy missing", { sourcePaths: [`${s.folder}/none`] });
  await s.tree("refused copies");
  const first = await commit("copy", { draftIds: [one, two], text: `See @[pic.png](attachment:${two}) é` });
  await s.tree("committed");
  if (first) await s.act("revert", () => s.run(first.revert), "full");
  await s.tree("reverted");
  const second = await commit("copy again", { draftIds: [one, two] });
  if (second) await s.act("accept", () => s.run(second.accept));
  await s.tree("accepted");
  await commit("copy path", { sourcePaths: [s.source("from é.txt")] });
  await commit("copy empty", {});
  await s.look("channel copies");
  await s.send("delivered", { channelId: "channel-1", idempotencyKey: "delivered" });
  await s.effect("delete copies", (mailbox) =>
    mailbox.deleteChannelMessageCopies("channel-1", [s.message("copy again"), s.message("delivered"), "unknown"]),
  );
  await s.effect("delete copy", (mailbox) => mailbox.deleteChannelMessageCopy("channel-1", s.message("copy empty")));
  await s.effect("delete copy of other channel", (mailbox) =>
    mailbox.deleteChannelMessageCopy("channel-2", s.message("copy path")),
  );
  await s.effect("delete all copies", (mailbox) =>
    mailbox.deleteChannelMessageCopies("channel-1", "all", "mailbox:all"),
  );
  await s.look("copies deleted");
  await s.tree("copies deleted");
}

async function owners(s: Session): Promise<void> {
  const generated = async (name: string, ownerAgentId: string, ownerThreadId: string | null) =>
    s.keepFiles([
      await s.effect(`generate ${name}`, (mailbox) =>
        mailbox.storeGeneratedAttachment({ bytes: PNG, name, mimeType: "image/png", ownerAgentId, ownerThreadId }),
      ),
    ]);
  await generated("alpha.png", "alpha", "thread-alpha");
  await generated("alpha-none.png", "alpha", null);
  await generated("alpha-channel.png", "alpha", "thread-channel");
  await generated("beta.png", "beta", "thread-beta");
  await s.send("kept file", { recipientAgentIds: ["alpha", "beta"], draftIds: [await s.draft("both.txt")] });
  await s.send("only alpha", { draftIds: [await s.draft("alpha.txt")], idempotencyKey: "only-alpha" });
  await s.send("from alpha", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta", "gamma"],
    idempotencyKey: "from-alpha",
  });
  await s.effect("react alpha", (mailbox) => mailbox.setReaction("alpha", s.message("kept file"), USER, "👍"));
  await s.effect("react by alpha", (mailbox) =>
    mailbox.setReaction("beta", s.message("kept file"), agent("alpha"), "🎉"),
  );
  await s.tree("owned files");
  await s.effect("delete agent alpha", (mailbox) => mailbox.deleteAgentData("alpha", ["thread-channel"]), "full");
  await s.tree("agent deleted");
  await s.effect("delete unknown agent", (mailbox) => mailbox.deleteAgentData("nobody"));
  await s.effect("delete channel", (mailbox) => mailbox.deleteChannelData("channel-1", ["thread-channel"]), "full");
  await s.tree("channel deleted");
  await s.effect("delete unknown channel", (mailbox) => mailbox.deleteChannelData("nothing"));
  const unblock = s.mailbox.blockAgentDeliveries("gamma");
  await s.send("to deleted", { recipientAgentIds: ["beta", "gamma"] });
  await s.step("prepare blocked", () => typeof s.mailbox.prepareDelivery(["gamma"]));
  await s.act("unblock", unblock);
  await s.send("to unblocked", { recipientAgentIds: ["beta", "gamma"] });
  const path = s.source("racing.txt");
  await s.act("block while files are copied", async () => {
    const sending = s.run(s.mailbox.enqueue(s.input("racing", { recipientAgentIds: ["gamma"], sourcePaths: [path] })));
    const release = s.mailbox.blockAgentDeliveries("gamma");
    const answer = await sending.catch((error: Error) => error.message);
    release();
    return answer;
  });
  await s.step("prepared before the block", () => {
    const validate = s.mailbox.prepareDelivery(["gamma", "beta"]);
    validate();
    s.mailbox.blockAgentDeliveries("beta")();
    validate();
  });
  await s.tree("racing");
}

function raise(message: string): never {
  throw new Error(message);
}
