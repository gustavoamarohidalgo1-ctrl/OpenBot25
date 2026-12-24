import { agent, digest, type EnqueueInput, type Part, routine, Session, USER } from "./session";

const TEXTS: Readonly<Record<string, string>> = {
  accents: "  Última revisión 🚀 — “comillas” Straße İstanbul 東京 ",
  separators: "a\u2028b\u2029c\r\nd\te",
  marks: "\u00a0\ufeffnul\u0000mark \\ \"q\" 'x' </script> 100% _done_\u0085",
  half: "half \ud83d emoji \udc00 end",
  reference: "see @[no file](attachment:gone) and @[](attachment:x) @[a\nb](attachment:y) @[open",
};

const ORIGIN = {
  linkId: "link-é",
  authorId: "author-1",
  authorName: "Zoë 🚀",
  platformMessageId: "platform-1",
  mentioned: true,
  replyTo: { authorName: "Ana", text: "Antes", sentAt: "2026-03-04T05:06:07.000Z" },
};

export const queue: Part = async (context) => {
  const s = new Session(context, "queue");
  await s.look("before open");
  await s.open();
  await s.act("open again", () => s.run(s.mailbox.initialize()));
  await refusedInputs(s);
  s.agents.push("gamma");
  await s.send("user");
  await s.send("many", { recipientAgentIds: ["gamma", "alpha", "gamma", "beta"], idempotencyKey: "many:1:2" }, "full");
  for (const [alias, text] of Object.entries(TEXTS)) await s.send(alias, { text, recipientAgentIds: ["beta"] });
  await keys(s);
  await variants(s);
  await order(s);
  await cancellations(s);
  await reactions(s);
  await s.look("end");
  await s.reopen();
  s.close();
  await longTexts(context);
};

async function refusedInputs(s: Session): Promise<void> {
  const refused: Readonly<Record<string, Partial<EnqueueInput>>> = {
    "no recipient": { recipientAgentIds: [] },
    "task with two": { recipientAgentIds: ["alpha", "beta"], taskId: "t1" },
    "33 recipients": { recipientAgentIds: Array.from({ length: 33 }, (_, index) => `agent-${index}`) },
    "empty recipient": { recipientAgentIds: ["alpha", ""] },
    "long recipient": { recipientAgentIds: ["é".repeat(129)] },
    "long key": { idempotencyKey: "k".repeat(129) },
    "long text": { text: "x".repeat(100_001) },
    "long emoji text": { text: "😀".repeat(50_001) },
    "empty text": { text: "" },
    "blank text": { text: " \u00a0\ufeff\u2028\n" },
    "gone draft": { draftIds: ["gone"] },
    "gone voice": { voiceRecordingDraftId: "gone" },
    "11 paths": { sourcePaths: Array.from({ length: 11 }, (_, index) => `/none/${index}`) },
    "missing path": { sourcePaths: [`${s.folder}/none.txt`] },
  };
  for (const [label, input] of Object.entries(refused))
    await s.act(`refuse ${label}`, () => s.run(s.mailbox.enqueue(s.input("x", input))));
}

async function keys(s: Session): Promise<void> {
  const early = new Date(Date.now() - 60_000);
  await s.send("same key", { text: "Other text", recipientAgentIds: ["beta"], idempotencyKey: "many:1:2" });
  await s.send("keyed", { idempotencyKey: "keep:é:1", taskId: "task-1" });
  await s.send("limit key", { idempotencyKey: `keep:${"k".repeat(123)}`, recipientAgentIds: ["r".repeat(128)] });
  await s.act("forget none", () => s.mailbox.forgetIdempotencyKeys("keep:", early), "full");
  await s.act("forget other prefix", () => s.mailbox.forgetIdempotencyKeys("nope:", new Date(Date.now() + 60_000)));
  await s.act("forget prefix", () => s.mailbox.forgetIdempotencyKeys("keep:", new Date(Date.now() + 60_000)), "full");
  await s.act("forget invalid date", () => s.mailbox.forgetIdempotencyKeys("many:", new Date(Number.NaN)), "full");
  await s.send("after forget", { idempotencyKey: "single:1:2" });
  await s.act("forget one", () => s.mailbox.forgetIdempotencyKey("single:1:2"), "full");
  await s.act("forget unknown", () => s.mailbox.forgetIdempotencyKey("never"), "full");
  await s.send("key again", { idempotencyKey: "single:1:2" });
}

async function variants(s: Session): Promise<void> {
  await s.send("member", { senderMember: { id: "member-1", name: "Zoë 🚀" } });
  await s.send("member on agent", {
    sender: agent("beta"),
    senderMember: { id: "member-1", name: "Zoë" },
    requesterIds: ["member-1", "member-é"],
  });
  await s.send("no requesters", { sender: agent("beta"), requesterIds: [], heldRequestIds: ["r1"] });
  await s.send("user requesters", { requesterIds: ["member-1"], expectsReply: false });
  await s.send("routine", { sender: routine("run-1", `${"🚀".repeat(39)}aéz`), taskId: "task-1" });
  await s.send("short routine", { sender: routine("run-2"), expectsReply: true });
  await s.send("welcome", { welcome: true, agentSetup: true, recipientAgentIds: ["beta"] });
  await s.send("not welcome", { welcome: false, agentSetup: false, replyToMessageId: "", recipientAgentIds: ["beta"] });
  await s.send("channel", { channelId: "channel-1" });
  await s.send("messaging", { messaging: ORIGIN });
  await s.send("returned", { sender: agent("beta"), messagingReturn: ORIGIN, recipientAgentIds: ["gamma"] });
  await s.send("held", {
    sender: agent("beta"),
    senderTaskId: "task-2",
    heldRequestIds: [s.message("no requesters")],
    recipientAgentIds: ["gamma"],
  });
  await s.look("variants");
  await s.act("no messaging lane", () => s.mailbox.useMessagingLane((agentId) => agentId !== "alpha"));
  await s.step("in messaging lane", () => [
    s.mailbox.inMessagingLane("alpha", "link-é"),
    s.mailbox.inMessagingLane("beta", "link-é"),
  ]);
  await s.act("messaging lane again", () => s.mailbox.useMessagingLane(() => true));
  await s.act("task runs in provider", () => s.mailbox.useTaskRunsInProvider((_, taskId) => taskId === "task-2"));
  await s.step("provider answers", () => [
    s.mailbox.taskRunsInProvider("beta", "task-1"),
    s.mailbox.taskRunsInProvider("beta", "task-2"),
  ]);
  await s.look("task runs in provider");
  await s.act("task runs nowhere", () => s.mailbox.useTaskRunsInProvider(() => false));
}

async function order(s: Session): Promise<void> {
  const queued = () => s.mailbox.queuedDeliveryIds("alpha");
  const reorder = (label: string, ids: () => string[], agentId = "alpha") =>
    s.effect(`reorder ${label}`, (mailbox) => mailbox.reorderQueue(agentId, ids()));
  await reorder("reversed", () => queued().reverse());
  await reorder("same", queued);
  await reorder("missing one", () => queued().slice(1));
  await reorder("twice", () => [...queued().slice(1), queued()[1] ?? ""]);
  await reorder("unknown", () => [...queued().slice(1), "unknown"]);
  await reorder("empty", () => []);
  await reorder("other agent", queued, "beta");
  await reorder("nobody", () => [], "nobody");
  await s.start("user", "alpha-turn-1");
  await s.act("edit in queue", () => s.mailbox.beginQueueEdit("alpha", s.delivery("keyed"), "edit-1"));
  await reorder("around held", () => queued().reverse());
  await reorder("with held", () => [s.delivery("keyed"), ...queued().filter((id) => id !== s.delivery("keyed"))]);
  await s.act("edit ends", () => s.mailbox.finishQueueEdit("alpha", s.delivery("keyed"), "edit-1"));
  await s.effect("queue again", (mailbox) => mailbox.requeueRefused(s.delivery("user")));
  await s.look("order");
}

async function cancellations(s: Session): Promise<void> {
  const cancel = (label: string, agentId: string, id: string) =>
    s.effect(`cancel ${label}`, (mailbox) => mailbox.cancel(agentId, id));
  await cancel("first", "alpha", s.delivery("user"));
  await cancel("again", "alpha", s.delivery("user"));
  await cancel("other agent", "beta", s.delivery("keyed"));
  await cancel("unknown", "alpha", "unknown");
  await s.act("cancel now", () => s.mailbox.cancelNow("alpha", s.delivery("keyed")));
  await s.act("cancel now again", () => s.mailbox.cancelNow("alpha", s.delivery("keyed")));
  await s.act("begin before cancel", () => s.mailbox.beginQueueEdit("beta", s.delivery("half", "beta"), "edit-2"));
  await cancel("while edited", "beta", s.delivery("half", "beta"));
  await s.step("finished edit", () => [
    s.mailbox.finishedQueueEditAction("beta", s.delivery("half", "beta"), "edit-2"),
    s.mailbox.finishedQueueEditAction("beta", s.delivery("half", "beta"), "edit-9"),
    s.mailbox.finishedQueueEditAction("alpha", s.delivery("half", "beta"), "edit-2"),
  ]);
}

async function reactions(s: Session): Promise<void> {
  const react = (
    label: string,
    agentId: string,
    id: string,
    by: typeof USER | ReturnType<typeof agent>,
    emoji: string,
  ) => s.effect(`react ${label}`, (mailbox) => mailbox.setReaction(agentId, id, by, emoji || null));
  const message = s.message("many");
  await react("user", "alpha", message, USER, "👍");
  await react("same", "alpha", message, USER, "👍");
  await react("change", "alpha", message, USER, "❤️");
  await react("agent", "alpha", message, agent("beta"), "🎉");
  await react("second agent", "alpha", message, agent("alpha"), "🎉");
  await react("unknown message", "alpha", "provider-message-é", USER, "👩‍👩‍👧‍👦");
  await react("other agent", "gamma", message, USER, "👍");
  await react("remove", "alpha", message, USER, "");
  await react("remove again", "alpha", message, USER, "");
  await react("remove agent", "alpha", message, agent("beta"), "");
  await react("not an emoji", "alpha", message, USER, "words");
  await s.look("reactions");
}

async function longTexts(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "long");
  await s.effect("open", (mailbox) => mailbox.initialize(), "none");
  const texts = [
    "x".repeat(100_000),
    `é😀${"\u2028".repeat(40_000)}`,
    `${" ".repeat(200_000)}trimmed`,
    "😀".repeat(50_000),
  ];
  for (const [index, text] of texts.entries())
    await s.step(`send ${index}`, async () => {
      const receipt = await s.run(
        s.mailbox.enqueue(s.input(`long ${index}`, { text, idempotencyKey: `long-${index}` })),
      );
      s.learn(`long ${index}`, receipt);
      return receipt;
    });
  const read = () => ({
    queue: s.mailbox.listQueue("alpha").deliveries.map(({ text }) => digest(text)),
    conversation: s.mailbox.conversationMessages("alpha").map(({ text }) => digest(text)),
    delivery: digest(s.mailbox.getDelivery(s.delivery("long 1"))?.delivery.text ?? ""),
    next: digest(s.mailbox.nextQueued("alpha")?.delivery.text ?? ""),
  });
  await s.step("texts", read);
  await s.rows("texts");
  await s.step("33 agents", async () => {
    const recipientAgentIds = Array.from({ length: 32 }, (_, index) => `agent-${index}`);
    const receipt = await s.run(s.mailbox.enqueue(s.input("wide", { recipientAgentIds, idempotencyKey: "wide" })));
    s.learn("wide", receipt);
    return receipt;
  });
  await s.reopen("again", undefined, "none");
  await s.step("texts again", read);
  await s.step("wide again", () => s.mailbox.receiptForKey("wide"));
  s.close();
}
