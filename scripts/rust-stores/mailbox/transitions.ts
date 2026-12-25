import type { Effect } from "effect";
import type { MailboxStore } from "../../../src/backend/mailbox-store";
import { agent, type Part, routine, Session } from "./session";

type Change = (mailbox: MailboxStore, id: string) => Effect.Effect<unknown, { readonly cause: unknown }>;

const REASON = "Failed with Bearer abcdef123456 é🚀 \ud83d half";
const RESUME = { turnId: "old", workSteps: "Step 1\nPaso 2 é🚀", previousTurnIds: ["zero", "one", "zero"] };

const CHANGES: Readonly<Record<string, Change>> = {
  start: (mailbox, id) => mailbox.markStarting(id),
  run: (mailbox, id) => mailbox.markRunning(id, "run-turn"),
  complete: (mailbox, id) => mailbox.markTerminal(id, "completed"),
  fail: (mailbox, id) => mailbox.markTerminal(id, "failed", REASON),
  interrupt: (mailbox, id) => mailbox.markTerminal(id, "interrupted"),
  steer: (mailbox, id) => mailbox.markSteering(id, "steer-turn"),
  "restore steer": (mailbox, id) => mailbox.restoreUnsteered(id, "base-turn"),
  "restore other steer": (mailbox, id) => mailbox.restoreUnsteered(id, "wrong"),
  "move steer": (mailbox, id) => mailbox.moveSteerToTurn("alpha", id),
  "move steer of other": (mailbox, id) => mailbox.moveSteerToTurn("beta", id),
  fallback: (mailbox, id) => mailbox.markSteerFallback(id, "steer-failed"),
  restore: (mailbox, id) => mailbox.restoreQueued(id),
  retry: (mailbox, id) => mailbox.requeueFailed(id),
  refuse: (mailbox, id) => mailbox.requeueRefused(id, RESUME),
  "refuse finished": (mailbox, id) => mailbox.requeueRefused(id, undefined, true),
  restart: (mailbox, id) => mailbox.requeueAfterRestart(id, false),
  "restart routine": (mailbox, id) => mailbox.requeueAfterRestart(id, true),
  plan: (mailbox, id) => mailbox.requeueForPlan(id, "plan-turn"),
  recover: (mailbox, id) => mailbox.markTerminal(id, "interrupted", REASON),
  cancel: (mailbox, id) => mailbox.cancel("alpha", id),
};

const STATES: Readonly<Record<string, readonly Change[]>> = {
  queued: [],
  starting: [(mailbox, id) => mailbox.markStarting(id)],
  running: [(mailbox, id) => mailbox.markStarting(id), (mailbox, id) => mailbox.markRunning(id, "base-turn")],
  completed: [
    (mailbox, id) => mailbox.markStarting(id),
    (mailbox, id) => mailbox.markRunning(id, "base-turn"),
    (mailbox, id) => mailbox.markTerminal(id, "completed"),
  ],
  failed: [
    (mailbox, id) => mailbox.markStarting(id),
    (mailbox, id) => mailbox.markRunning(id, "base-turn"),
    (mailbox, id) => mailbox.markTerminal(id, "failed", "no"),
  ],
  interrupted: [
    (mailbox, id) => mailbox.markStarting(id),
    (mailbox, id) => mailbox.markTerminal(id, "interrupted", "stop"),
  ],
  cancelled: [(mailbox, id) => mailbox.cancel("alpha", id)],
  steering: [(mailbox, id) => mailbox.markSteering(id, "base-turn")],
  steered: [
    (mailbox, id) => mailbox.markSteerFallback(id, "provider-unsupported"),
    (mailbox, id) => mailbox.markSteering(id, "base-turn"),
    (mailbox, id) => mailbox.markTerminal(id, "completed"),
  ],
};

export const transitions: Part = async (context) => {
  for (const [state, before] of Object.entries(STATES)) {
    const s = new Session(context, `transition-${state}`);
    await s.open("none");
    for (const [change, apply] of Object.entries(CHANGES)) {
      const receipt = await s.run(s.mailbox.enqueue(s.input(change)));
      s.learn(change, receipt);
      const id = s.delivery(change);
      for (const step of before) await s.run(step(s.mailbox, id));
      await s.step(change, () => s.run(apply(s.mailbox, id)));
      await s.step(`${change} delivery`, () => s.mailbox.getDelivery(id));
    }
    await s.rows("end");
    await s.reopen("reopen", undefined, "light");
    s.close();
  }
  await continuations(context);
  await restartedWork(context);
  await unknown(context);
};

async function continuations(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "continuations");
  await s.open("none");
  const refuse = (alias: string, resume = RESUME) =>
    s.effect(`refuse ${alias}`, (mailbox) => mailbox.requeueRefused(s.delivery(alias), resume));
  await s.send("first");
  await s.start("first", "alpha-1");
  await refuse("first");
  await s.start("first", "one");
  await refuse("first", { ...RESUME, turnId: "one", workSteps: "", previousTurnIds: [] });
  await s.send("tasked", { taskId: "task-1" });
  await s.start("tasked", "alpha-2");
  await refuse("tasked");
  await s.send("in channel", { channelId: "channel-1" });
  await s.start("in channel", "alpha-3");
  await refuse("in channel");
  await s.look("refused");
  const recaps = (label: string, steps: ReadonlyMap<string, string>, lane: string | null, agentId = "alpha") =>
    s.effect(`recaps ${label}`, (mailbox) => mailbox.markContinuationRecapsSent(agentId, steps, lane));
  const steps = new Map([
    ["old", RESUME.workSteps],
    ["one", ""],
  ]);
  await recaps("none", new Map(), null);
  await recaps("other steps", new Map([["old", "Other"]]), null);
  await recaps("other agent", steps, null, "beta");
  await recaps("main lane", steps, null);
  await recaps("main lane again", steps, null);
  await recaps("task lane", steps, "task-1");
  await recaps("channel lane", steps, "\u0001channel:channel-1");
  await s.effect("cancel sent", (mailbox) => mailbox.cancel("alpha", s.delivery("in channel")));
  await s.finish("first", "alpha-4");
  const plan = (alias: string, turn: string) =>
    s.effect(`plan ${alias} ${turn}`, (mailbox) => mailbox.requeueForPlan(s.delivery(alias), turn));
  await s.start("tasked", "alpha-5");
  await plan("tasked", "alpha-5");
  await s.send("planned");
  await s.start("planned", "alpha-6");
  await plan("planned", "alpha-6");
  await s.look("planned");
  await s.start("planned", "alpha-7");
  await plan("planned", "alpha-7");
  await s.send("behind plan");
  await s.send("beta plan", { recipientAgentIds: ["beta"] });
  await s.start("beta plan", "beta-1", "beta");
  await s.effect("plan beta", (mailbox) => mailbox.requeueForPlan(s.delivery("beta plan", "beta"), "beta-1"), "full");
  await s.effect("reorder with plan", (mailbox) =>
    mailbox.reorderQueue("alpha", mailbox.queuedDeliveryIds("alpha").reverse()),
  );
  await s.effect("settle other lane", (mailbox) => mailbox.settlePlanContinuations("alpha", "task-9"));
  await s.effect("settle main lane", (mailbox) => mailbox.settlePlanContinuations("alpha", null), "full");
  await s.effect("settle all", (mailbox) => mailbox.settlePlanContinuations("alpha"), "full");
  await s.effect("settle nothing", (mailbox) => mailbox.settlePlanContinuations("alpha"));
  await s.reopen();
  await s.effect("settle beta", (mailbox) => mailbox.settlePlanContinuations("beta"), "full");
  s.close();
}

async function restartedWork(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "restarted");
  await s.open("none");
  const restart = (alias: string, routineRetry: boolean) =>
    s.effect(`restart ${alias} ${routineRetry}`, (mailbox) =>
      mailbox.requeueAfterRestart(s.delivery(alias), routineRetry),
    );
  await s.send("request", { sender: agent("alpha"), recipientAgentIds: ["beta"], idempotencyKey: "request:alpha:1:0" });
  await s.finish("request", "beta-1", "beta");
  await s.send("answer", {
    sender: agent("beta"),
    replyToMessageId: s.message("request"),
    expectsReply: false,
    idempotencyKey: "reply:beta:beta-1:0",
  });
  await s.start("answer", "alpha-1");
  await restart("answer", true);
  await restart("answer", false);
  await s.look("restarted answer");
  await s.start("answer", "alpha-2");
  await restart("answer", false);
  await s.send("scheduled", { sender: routine("run-1"), idempotencyKey: "routine:run-1" });
  await s.effect("start scheduled", (mailbox) => mailbox.markStarting(s.delivery("scheduled")));
  await restart("scheduled", false);
  await restart("scheduled", true);
  await s.look("restarted routine");
  await s.effect("refuse restarted", (mailbox) => mailbox.markStarting(s.delivery("scheduled")));
  await s.effect("resume restarted", (mailbox) => mailbox.requeueRefused(s.delivery("scheduled"), RESUME), "full");
  await s.send("from person", { idempotencyKey: "person" });
  await s.start("from person", "alpha-3");
  await restart("from person", true);
  await restart("from person", false);
  await s.effect(
    "recover person",
    (mailbox) => mailbox.markTerminal(s.delivery("from person"), "interrupted", REASON),
    "full",
  );
  await s.reopen();
  await s.look("after reopen");
  s.close();
}

async function unknown(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "unknown");
  await s.open("none");
  for (const [change, apply] of Object.entries(CHANGES))
    await s.step(change, () => s.run(apply(s.mailbox, "unknown-é")));
  await s.step("verify", () => s.run(s.mailbox.verifyDeliveryAttachments("unknown-é")));
  await s.rows("end");
  s.close();
}
