import { agent, type EnqueueInput, type Part, routine, Session, USER } from "./session";

const ROUNDS = 66;
const SEEDS = [7, 20_261, 990_001];

function randomFrom(seed: number) {
  let value = seed;
  const next = (limit: number): number => {
    value = (Math.imul(value, 1_103_515_245) + 12_345) & 0x7fffffff;
    return Math.floor((value / 0x80000000) * limit);
  };
  const pick = <Item>(items: readonly Item[]): Item | undefined => items[next(items.length)];
  const chance = (percent: number) => next(100) < percent;
  return { next, pick, chance };
}

export const workload: Part = async (context) => {
  for (const seed of SEEDS) await mixedWork(context, seed);
};

async function mixedWork(context: Parameters<Part>[0], seed: number): Promise<void> {
  const s = new Session(context, `work-${seed}`);
  const { next, pick, chance } = randomFrom(seed);
  await s.open("none");
  const order = new Map<string, number>();
  const statuses = (wanted: readonly string[]) =>
    [...s.deliveries].flatMap(([alias, id]) => {
      const delivery = s.mailbox.getDelivery(id)?.delivery;
      return delivery && wanted.includes(delivery.status) ? [{ alias, id, delivery }] : [];
    });
  const someone = () => (chance(55) ? "alpha" : "beta");
  const turnOf = (agentId: string) => {
    const count = (order.get(agentId) ?? 0) + 1;
    order.set(agentId, count);
    const turn = `${agentId}-${count}`;
    s.turns.add(turn);
    return turn;
  };
  const lastTurn = (agentId: string) => `${agentId}-${order.get(agentId) ?? 0}`;

  const letter = (index: number): Partial<EnqueueInput> => {
    const recipient = someone();
    const other = recipient === "alpha" ? "beta" : "alpha";
    const known = [...s.messages.values()].slice(-6);
    const replyToMessageId = chance(60) ? (pick(known) ?? null) : null;
    const text = `Letter ${index} é🚀`;
    switch (next(8)) {
      case 0:
      case 1:
        return { text, recipientAgentIds: [recipient], idempotencyKey: `user-${index}` };
      case 2:
        return {
          text,
          sender: routine(`run-${index}`),
          recipientAgentIds: [recipient],
          idempotencyKey: `routine-${index}`,
          ...(chance(40) ? { taskId: "task-1" } : {}),
        };
      case 3:
        return {
          text,
          recipientAgentIds: [recipient],
          idempotencyKey: `chat-${index}`,
          messaging: {
            linkId: "link-1",
            authorId: "author",
            authorName: "Zoë",
            platformMessageId: `platform-${next(3)}`,
          },
        };
      case 4:
        return {
          text,
          channelId: "channel-1",
          recipientAgentIds: [recipient],
          idempotencyKey: `channel-${index}`,
        };
      default:
        return {
          text,
          sender: agent(chance(85) ? other : recipient),
          recipientAgentIds: [recipient],
          replyToMessageId,
          idempotencyKey: `letter:${other}:${lastTurn(other)}:${index}`,
          ...(chance(50) ? { expectsReply: false } : {}),
          ...(chance(25) ? { taskId: `task-${1 + next(2)}` } : {}),
          ...(chance(35) ? { senderTaskId: `task-${1 + next(2)}` } : {}),
          ...(chance(35) ? { heldRequestIds: known.slice(0, 2) } : {}),
          ...(chance(25)
            ? {
                messagingReturn: {
                  linkId: "link-1",
                  authorId: "author",
                  authorName: "Zoë",
                  platformMessageId: `platform-${next(3)}`,
                },
              }
            : {}),
        };
    }
  };

  const change = async (label: string): Promise<void> => {
    const roll = next(100);
    const run = (name: string, effect: Parameters<Session["effect"]>[1]) => s.effect(`${label} ${name}`, effect);
    if (roll < 34) {
      const queued = pick(statuses(["queued"]));
      if (!queued) return;
      const agentId = queued.delivery.recipientAgentId;
      const id = s.mailbox.nextQueued(agentId, s.mailbox.laneIdForDelivery(queued.id))?.delivery.id ?? queued.id;
      const turn = turnOf(agentId);
      if (chance(15)) return void (await run("steer", (mailbox) => mailbox.markSteering(id, turn)));
      await run("start", (mailbox) => mailbox.markStarting(id));
      return void (await run("run", (mailbox) => mailbox.markRunning(id, turn)));
    }
    if (roll < 64) {
      const working = pick(statuses(["starting", "running"]));
      if (!working) return;
      const { id, delivery } = working;
      const turn = delivery.turnId ?? lastTurn(delivery.recipientAgentId);
      switch (next(12)) {
        case 0:
          return void (await run("fail", (mailbox) => mailbox.markTerminal(id, "failed", `Failed ${label}`)));
        case 1:
          return void (await run("interrupt", (mailbox) => mailbox.markTerminal(id, "interrupted")));
        case 2:
          return void (await run("plan", (mailbox) => mailbox.requeueForPlan(id, turn)));
        case 3:
          return void (await run("limit", (mailbox) =>
            mailbox.requeueRefused(id, { turnId: turn, workSteps: "Steps", previousTurnIds: [turn] }),
          ));
        case 4:
          return void (await run("restart", (mailbox) => mailbox.requeueAfterRestart(id, chance(50))));
        case 5:
          return void (await run("move steer", (mailbox) => mailbox.moveSteerToTurn(delivery.recipientAgentId, id)));
        case 6:
          return void (await run("unsteer", (mailbox) => mailbox.restoreUnsteered(id, turn)));
        default:
          return void (await run("complete", (mailbox) => mailbox.markTerminal(id, "completed")));
      }
    }
    const agentId = someone();
    const queued = pick(statuses(["queued"]).filter(({ delivery }) => delivery.recipientAgentId === agentId));
    switch (next(9)) {
      case 0:
        return void (await run("settle", (mailbox) => mailbox.settlePlanContinuations(agentId)));
      case 1:
        return void (await run("recaps", (mailbox) =>
          mailbox.markContinuationRecapsSent(agentId, new Map([...s.turns].map((turn) => [turn, "Steps"])), null),
        ));
      case 2:
        return void (await run("reorder", (mailbox) =>
          mailbox.reorderQueue(agentId, mailbox.queuedDeliveryIds(agentId).reverse()),
        ));
      case 3: {
        const message = pick([...s.messages.values()]) ?? "";
        const emoji = pick(["👍", "❤️", null]) ?? null;
        const actor = chance(50) ? USER : agent(agentId === "alpha" ? "beta" : "alpha");
        return void (await run("react", (mailbox) => mailbox.setReaction(agentId, message, actor, emoji)));
      }
      case 4:
        return void (await run("return answers", (mailbox) => mailbox.returnTaskAnswers(agentId, "task-1")));
      case 5: {
        if (!queued) return;
        if (chance(50)) return void (await run("cancel", (mailbox) => mailbox.cancel(agentId, queued.id)));
        return void (await s.act(`${label} edit`, () => {
          if (queued.delivery.editing) s.mailbox.cancelNow(agentId, queued.id);
          else s.mailbox.beginQueueEdit(agentId, queued.id, `edit-${label}`);
        }));
      }
      case 6: {
        const failed = pick(statuses(["failed"]));
        if (!failed) return;
        s.keys.add(`failed-request:${failed.id}`);
        if (chance(40)) return void (await run("retry", (mailbox) => mailbox.requeueFailed(failed.id)));
        return void (await run("answer failed", (mailbox) =>
          mailbox.answerFailedRequest(
            failed.id,
            () => true,
            () => true,
          ),
        ));
      }
      case 7: {
        const done = pick(statuses(["completed", "cancelled", "interrupted"]));
        if (!done) return;
        return void (await run("delete shown", (mailbox) =>
          mailbox.deleteShownMessage(done.delivery.recipientAgentId, done.id),
        ));
      }
      default:
        if (queued) await run("move", (mailbox) => mailbox.moveToTask(agentId, queued.id, "task-2"));
    }
  };

  for (let index = 0; index < ROUNDS; index += 1) {
    if (index % 3 === 0) await s.send(`l${index}`, letter(index));
    else await change(String(index));
    if (index === ROUNDS - 1) await s.look(`${index}`);
    if (index === 40) await s.reopen(`reopen ${index}`);
  }
  s.close();
}
