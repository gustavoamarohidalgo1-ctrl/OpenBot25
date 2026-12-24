import { agent, type Part, routine, Session, USER } from "./session";

const origin = (platformMessageId: string, linkId = "link-1") => ({
  linkId,
  authorId: "author-1",
  authorName: "Zoë",
  platformMessageId,
});

export const requests: Part = async (context) => {
  await teammates(context);
  await sideTasks(context);
  await movedMessages(context);
  await messaging(context);
  await routineRuns(context);
  await failedRequests(context);
};

async function teammates(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "teammates");
  s.agents.push("gamma");
  await s.open("none");
  await s.send("ask", { idempotencyKey: "user:1" });
  await s.start("ask", "alpha-1");
  await s.send("request", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta", "gamma"],
    requesterIds: ["member-1"],
    replyToMessageId: s.message("ask"),
    idempotencyKey: "request:alpha:alpha-1:0",
  });
  await s.look("requested");
  await s.start("request", "beta-1", "beta");
  await s.effect("complete ask", (mailbox) => mailbox.markTerminal(s.delivery("ask"), "completed"), "full");
  await s.send("progress", {
    sender: agent("beta"),
    replyToMessageId: s.message("request"),
    idempotencyKey: "update:beta:beta-1:0",
  });
  await s.send("nested", {
    sender: agent("beta"),
    recipientAgentIds: ["gamma"],
    replyToMessageId: s.message("request"),
    idempotencyKey: "request:beta:beta-1:1",
  });
  await s.look("nested");
  await s.send("answer", {
    sender: agent("beta"),
    replyToMessageId: s.message("request"),
    expectsReply: false,
    idempotencyKey: "reply:beta:beta-1:2",
  });
  await s.look("answered while running");
  await s.effect("fail answered", (mailbox) =>
    mailbox.markTerminal(s.delivery("request", "beta"), "failed", "Lost after the answer"),
  );
  await s.finish("request", "gamma-1", "gamma");
  await s.look("one silent");
  await s.send("auto result", {
    sender: agent("gamma"),
    replyToMessageId: s.message("request"),
    expectsReply: false,
    idempotencyKey: `auto-result:${s.delivery("request", "gamma")}`,
  });
  await s.look("auto result");
  await s.start("answer", "alpha-2");
  await s.effect("steer auto result", (mailbox) => mailbox.markSteering(s.delivery("auto result"), "alpha-2"));
  await s.look("answers run");
  await s.effect("move steer", (mailbox) => mailbox.moveSteerToTurn("alpha", s.delivery("auto result")), "full");
  await s.effect("complete answer", (mailbox) => mailbox.markTerminal(s.delivery("answer"), "completed"));
  await s.effect("complete steered", (mailbox) => mailbox.markTerminal(s.delivery("auto result"), "completed"), "full");
  await s.send("follow up", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta"],
    replyToMessageId: s.message("answer"),
    idempotencyKey: "reply:alpha:alpha-2:0",
  });
  await s.send("other words", { sender: agent("alpha"), recipientAgentIds: ["beta"], expectsReply: false });
  await s.send("to self", { sender: agent("alpha"), idempotencyKey: "request:alpha:alpha-2:1" });
  await s.look("followed up");
  await s.finish("follow up", "beta-2", "beta", "interrupted");
  await s.look("interrupted");
  await s.reopen();
  s.close();
}

async function sideTasks(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "tasks");
  await s.open("none");
  await s.send("ask", { sender: agent("beta"), idempotencyKey: "request:beta:beta-0:0" });
  await s.start("ask", "alpha-1");
  await s.send("task start", {
    sender: agent("alpha"),
    taskId: "task-1",
    heldRequestIds: [s.message("ask")],
    idempotencyKey: "task:alpha:alpha-1:0",
  });
  await s.effect("complete ask", (mailbox) => mailbox.markTerminal(s.delivery("ask"), "completed"), "full");
  await s.start("task start", "alpha-2");
  await s.look("task runs");
  await s.send("task request", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta"],
    senderTaskId: "task-1",
    heldRequestIds: [s.message("ask"), "another"],
    idempotencyKey: "request:alpha:alpha-2:0",
  });
  await s.effect(
    "complete task turn",
    (mailbox) => mailbox.markTerminal(s.delivery("task start"), "completed"),
    "full",
  );
  await s.finish("task request", "beta-1", "beta");
  await s.look("teammate silent");
  await s.send("task answer", {
    sender: agent("beta"),
    taskId: "task-1",
    replyToMessageId: s.message("task request"),
    expectsReply: false,
    idempotencyKey: "reply:beta:beta-1:0",
  });
  await s.send("task person", { taskId: "task-1", text: "From a person" });
  await s.look("task answered");
  await s.effect("return answers", (mailbox) => mailbox.returnTaskAnswers("alpha", "task-1"), "full");
  await s.effect("return answers again", (mailbox) => mailbox.returnTaskAnswers("alpha", "task-1"));
  await s.effect("return answers of nobody", (mailbox) => mailbox.returnTaskAnswers("nobody", "task-1"));
  await s.act("task runs in provider", () => s.mailbox.useTaskRunsInProvider((agentId) => agentId === "alpha"), "full");
  await s.act("task ended", () => s.mailbox.useTaskRunsInProvider(() => false));
  await s.finish("task person", "alpha-3");
  await s.send("report", {
    sender: agent("alpha"),
    senderTaskId: "task-1",
    expectsReply: false,
    idempotencyKey: "report:alpha:alpha-3:0",
  });
  await s.send("second report", {
    sender: agent("alpha"),
    senderTaskId: "task-2",
    expectsReply: false,
    idempotencyKey: "report:alpha:alpha-4:0",
  });
  await s.send("person", { text: "Hello" });
  await s.send("person again", { text: "Hello again" });
  await s.look("reports wait");
  await s.start("report", "alpha-5");
  await s.send("answer in report", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta"],
    replyToMessageId: s.message("ask"),
    expectsReply: false,
    idempotencyKey: "reply:alpha:alpha-5:0",
  });
  await s.look("answered in report");
  await s.start("task answer", "alpha-5");
  await s.send("task routine", { sender: routine("run-1"), taskId: "task-3" });
  await s.look("routine in task");
  await s.reopen();
  s.close();
}

async function movedMessages(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "moves");
  await s.open("none");
  const move = (alias: string, taskId = "task-1", agentId = "alpha") =>
    s.effect(`move ${alias} ${taskId} ${agentId}`, (mailbox) => mailbox.moveToTask(agentId, s.delivery(alias), taskId));
  s.tasks.add("task-1");
  await s.send("plain", { idempotencyKey: "plain" });
  await s.send("two", { recipientAgentIds: ["alpha", "beta"] });
  await s.send("agent", { sender: agent("beta") });
  await s.send("channel", { channelId: "channel-1" });
  await s.send("messaging", { messaging: origin("m1") });
  await s.send("running");
  await s.start("running", "alpha-1");
  for (const alias of ["plain", "plain", "two", "agent", "channel", "messaging", "running", "unknown"])
    await move(alias);
  await move("two", "task-1", "gamma");
  await s.look("moved");
  await s.reopen();
  s.close();
}

async function messaging(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "messaging");
  await s.open("none");
  await s.send("chat", { messaging: origin("m1"), idempotencyKey: "messaging:1" });
  await s.send("chat two", { messaging: origin("m2") });
  await s.send("beta chat", { messaging: origin("m1", "link-2"), recipientAgentIds: ["beta"] });
  await s.send("person");
  await s.look("queued");
  await s.start("chat", "alpha-1");
  await s.send("request", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta"],
    messagingReturn: origin("m1"),
    idempotencyKey: "request:alpha:alpha-1:0",
  });
  await s.send("second request", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta"],
    messagingReturn: origin("m2"),
    idempotencyKey: "request:alpha:alpha-1:1",
  });
  const returns = (label: string) =>
    s.step(`returns ${label}`, () => ({
      m1: s.mailbox.pendingMessagingReturns("link-1", "m1"),
      m2: s.mailbox.pendingMessagingReturns("link-1", "m2"),
      all: s.mailbox.pendingMessagingReturns("link-1", null),
      none: s.mailbox.pendingMessagingReturns("link-9", null),
      answer: s.mailbox.answerReturn([s.message("request")], ["alpha"]) ?? "none",
      same: s.mailbox.answerReturn([s.message("request"), s.message("request")], ["alpha"]) ?? "none",
      mixed: s.mailbox.answerReturn([s.message("request"), s.message("second request")], ["alpha"]) ?? "none",
      two: s.mailbox.answerReturn([s.message("request")], ["alpha", "beta"]) ?? "none",
      empty: s.mailbox.answerReturn([], []) ?? "none",
      unknown: s.mailbox.answerReturn(["unknown"], ["alpha"]) ?? "none",
    }));
  await returns("requested");
  await s.look("requested");
  await s.finish("request", "beta-1", "beta");
  await returns("teammate silent");
  await s.send("answer", {
    sender: agent("beta"),
    replyToMessageId: s.message("request"),
    expectsReply: false,
    idempotencyKey: "reply:beta:beta-1:0",
  });
  await returns("answered");
  await s.look("answer returns");
  await s.effect("complete chat", (mailbox) => mailbox.markTerminal(s.delivery("chat"), "completed"));
  await s.start("answer", "alpha-2");
  await returns("answer runs");
  await s.look("answer runs");
  await s.act("main lane", () => s.mailbox.useMessagingLane(() => false), "full");
  await returns("main lane");
  await s.send("plain request", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta"],
    idempotencyKey: "request:alpha:alpha-2:0",
  });
  await s.effect("complete answer", (mailbox) => mailbox.markTerminal(s.delivery("answer"), "completed"));
  await s.finish("person", "alpha-3", "alpha", "failed", "No credits");
  await s.finish("chat two", "alpha-3");
  await returns("end");
  await s.look("end");
  await s.reopen();
  s.close();
}

async function routineRuns(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "routines");
  s.agents.push("gamma");
  await s.open("none");
  await s.send("run", { sender: routine("run-1"), idempotencyKey: "routine:run-1" });
  await s.finish("run", "alpha-1");
  await s.send("request", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta", "gamma"],
    replyToMessageId: s.message("run"),
    idempotencyKey: "request:alpha:alpha-1:0",
  });
  await s.look("routine asks");
  await s.finish("request", "beta-1", "beta");
  await s.finish("request", "gamma-1", "gamma");
  await s.send("answer", {
    sender: agent("beta"),
    replyToMessageId: s.message("request"),
    expectsReply: false,
    idempotencyKey: "reply:beta:beta-1:0",
  });
  await s.send("update", {
    sender: agent("gamma"),
    expectsReply: false,
    idempotencyKey: "update:gamma:gamma-1:0",
  });
  await s.look("routine answered");
  await s.finish("answer", "alpha-2");
  await s.start("update", "alpha-3");
  await s.effect("limit in update", (mailbox) =>
    mailbox.requeueRefused(s.delivery("update"), { turnId: "alpha-3", workSteps: "", previousTurnIds: ["alpha-3"] }),
  );
  await s.finish("update", "alpha-4");
  await s.look("routine done");
  await s.send("second request", {
    sender: agent("alpha"),
    recipientAgentIds: ["beta"],
    idempotencyKey: "request:alpha:alpha-4:0",
  });
  await s.finish("second request", "beta-2", "beta");
  await s.send("second answer", {
    sender: agent("beta"),
    replyToMessageId: s.message("second request"),
    expectsReply: false,
    idempotencyKey: "reply:beta:beta-2:0",
  });
  await s.effect("steer second answer", (mailbox) => mailbox.markSteering(s.delivery("second answer"), "alpha-5"));
  s.turns.add("alpha-5");
  await s.effect("complete second answer", (mailbox) => mailbox.markTerminal(s.delivery("second answer"), "completed"));
  await s.look("chain");
  await s.reopen();
  s.close();
}

async function failedRequests(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "failed");
  await s.open("none");
  const report = (
    alias: string,
    options: { open?: boolean; exists?: boolean; recovered?: boolean; temporary?: boolean } = {},
  ) => {
    const { open = true, exists = true, recovered = false, temporary = false } = options;
    const delivery = s.delivery(alias, "beta");
    s.keys.add(`failed-request:${delivery}`);
    return s.effect(`answer ${alias} ${JSON.stringify(options)}`, (mailbox) =>
      mailbox.answerFailedRequest(
        delivery,
        () => open,
        () => exists,
        recovered,
        temporary,
      ),
    );
  };
  const ask = (alias: string, input: Parameters<Session["send"]>[1] = {}) =>
    s.send(alias, { sender: agent("alpha"), recipientAgentIds: ["beta"], ...input }, "none");
  await ask("queued");
  await report("queued");
  await ask("failed", { requesterIds: ["member-1"], senderTaskId: "task-1" });
  await s.finish("failed", "beta-1", "beta", "failed", `Limit é🚀 ${"x".repeat(1_990)}😀😀 tail`);
  await report("failed", { exists: false });
  await report("failed");
  await report("failed");
  await s.look("failure answered");
  await ask("temporary", { senderTaskId: "task-2" });
  await s.finish("temporary", "beta-2", "beta", "failed");
  await report("temporary", { open: false, temporary: true });
  await ask("interrupted");
  await s.finish("interrupted", "beta-3", "beta", "interrupted");
  await report("interrupted");
  await report("interrupted", { recovered: true });
  await ask("steered");
  await s.effect("steer", (mailbox) => mailbox.markSteering(s.delivery("steered", "beta"), "beta-4"), "none");
  await s.effect("stop steer", (mailbox) => mailbox.markTerminal(s.delivery("steered", "beta"), "interrupted"), "none");
  await report("steered");
  const silent: Readonly<Record<string, Parameters<Session["send"]>[1]>> = {
    person: { sender: USER },
    self: { sender: agent("beta") },
    channel: { channelId: "channel-1" },
    "no reply": { expectsReply: false },
    "reply to own": { replyToMessageId: "chain" },
  };
  await s.send("chain", { sender: agent("beta") }, "none");
  for (const [alias, input] of Object.entries(silent)) {
    await ask(alias, input?.replyToMessageId ? { replyToMessageId: s.message("chain") } : input);
    await s.finish(alias, "beta-5", "beta", "failed", "No");
    await report(alias);
  }
  await ask("replied");
  await s.finish("replied", "beta-6", "beta", "failed", "No");
  await s.send("reply", { sender: agent("beta"), replyToMessageId: s.message("replied") }, "none");
  await report("replied");
  await report("unknown");
  await s.look("end");
  s.close();
}
