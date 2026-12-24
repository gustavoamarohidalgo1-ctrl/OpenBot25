import type { MailboxStore } from "../../../src/backend/mailbox-store";
import type { Session } from "./session";

export type Answer = object | string | number | boolean | null | undefined;

export interface Read {
  readonly method: string;
  readonly key: string;
  readonly read: () => Answer;
}

type Subject = Pick<
  Session,
  "agents" | "messages" | "deliveries" | "turns" | "tasks" | "channels" | "links" | "keys" | "mailbox" | "generation"
>;

export const MESSAGING_LANE = "\u0001messaging";
export const channelLane = (channelId: string) => `\u0001channel:${channelId}`;

export function sameAnswer(value: Answer): string {
  const text = JSON.stringify(value, (_key, entry: Answer) => {
    if (entry instanceof Map) return { map: [...entry] };
    if (entry instanceof Set) return { set: [...entry] };
    return entry;
  });
  if (!Array.isArray(value) || value.length < 2) return text ?? "undefined";
  return value.some((item) => item?.source === "generated")
    ? JSON.stringify(value.map((item) => JSON.stringify(item)).sort())
    : text;
}

function reader() {
  const reads: Read[] = [];
  const add = (method: keyof MailboxStore, key: string, read: () => Answer) => {
    reads.push({ method, key, read });
  };
  return { reads, add };
}

const lanesOf = ({ tasks, channels }: Subject) => [null, ...tasks, MESSAGING_LANE, ...[...channels].map(channelLane)];

export function agentReads(subject: Subject): Read[] {
  const { mailbox, agents, tasks, links, turns, deliveries } = subject;
  const { reads, add } = reader();
  const lanes = lanesOf(subject);
  add("savedStateGeneration", "", () => subject.generation());
  for (const agent of agents) {
    add("listQueue", agent, () => mailbox.listQueue(agent));
    add("queuedExecutionDeliveryIds", agent, () => mailbox.queuedExecutionDeliveryIds(agent));
    add("taskRoutineDeliveries", agent, () => mailbox.taskRoutineDeliveries(agent));
    add("openWelcomeDelivery", agent, () => mailbox.openWelcomeDelivery(agent));
    add("channelLanes", agent, () => mailbox.channelLanes(agent));
    add("channelLanes", `${agent} queued`, () => mailbox.channelLanes(agent, true));
    add("sideLanes", agent, () => mailbox.sideLanes(agent));
    add("sideLanes", `${agent} queued`, () => mailbox.sideLanes(agent, true));
    add("queuedTaskIds", agent, () => mailbox.queuedTaskIds(agent));
    add("taskWork", agent, () => mailbox.taskWork(agent));
    add("conversationMessages", agent, () => mailbox.conversationMessages(agent));
    add("reactionsFor", agent, () => mailbox.reactionsFor(agent));
    add("senderAgentIdsForRecipient", agent, () => mailbox.senderAgentIdsForRecipient(agent));
    add("queuedDeliveryIds", agent, () => mailbox.queuedDeliveryIds(agent));
    add("startingDeliveryForAgent", agent, () => mailbox.startingDeliveryForAgent(agent)?.delivery.id);
    add("startingDeliveriesForAgent", agent, () => idsOf(mailbox.startingDeliveriesForAgent(agent)));
    add("hasUnfinishedDelivery", agent, () => mailbox.hasUnfinishedDelivery(agent));
    add("hasQueuedDelivery", agent, () => mailbox.hasQueuedDelivery(agent));
    add("hasStartedDelivery", agent, () => mailbox.hasStartedDelivery(agent));
    for (const channels of [true, false])
      for (const messaging of [true, false])
        add("hasUnfinishedDeliveryOutsideTasks", `${agent} ${channels} ${messaging}`, () =>
          mailbox.hasUnfinishedDeliveryOutsideTasks(agent, channels, [], messaging),
        );
    add("hasUnfinishedDeliveryOutsideTasks", `${agent} except`, () =>
      mailbox.hasUnfinishedDeliveryOutsideTasks(agent, true, mailbox.queuedDeliveryIds(agent).slice(0, 1)),
    );
    for (const lane of lanes) {
      add("nextQueued", `${agent} ${lane}`, () => mailbox.nextQueued(agent, lane)?.delivery.id);
      add("laneActive", `${agent} ${lane}`, () => mailbox.laneActive(agent, lane));
      add("laneRunningTurnIds", `${agent} ${lane}`, () => mailbox.laneRunningTurnIds(agent, lane));
      add("laneQueuedIds", `${agent} ${lane}`, () => mailbox.laneQueuedIds(agent, lane));
    }
  }
  for (const link of links) {
    add("pendingMessagingReturns", link, () => mailbox.pendingMessagingReturns(link, null));
    add("unresolvedMessagingDeliveries", link, () => idsOf(mailbox.unresolvedMessagingDeliveries(link)));
  }
  add("awaitedThreadRequests", "", () => mailbox.awaitedThreadRequests());
  add("unfinishedTaskDeliveries", "", () => mailbox.unfinishedTaskDeliveries());
  add("agentsWithEditHolds", "", () => mailbox.agentsWithEditHolds());
  add("unresolvedAgentIds", "", () => mailbox.unresolvedAgentIds());
  const positions = mailbox.queuedPositions();
  add("queuedPositions", "size", () => positions.size);
  for (const [alias, id] of deliveries) add("queuedPositions", alias, () => positions.get(id));
  add("listStoredFiles", "", () => storedFiles(mailbox));
  add("listRuntimeWork", "", () => mailbox.listRuntimeWork(agents, failedTurns(agents, turns)));
  for (const task of tasks) add("taskRequesterIds", task, () => mailbox.taskRequesterIds(task));
  return reads;
}

export const storedFiles = (mailbox: MailboxStore) =>
  mailbox
    .listStoredFiles()
    .map((file) => ({ ...file, createdAt: file.createdAt === null ? null : new Date(file.createdAt).toISOString() }));

const idsOf = (deliveries: readonly { readonly delivery: { readonly id: string } }[]) =>
  deliveries.map(({ delivery }) => delivery.id);

const failedTurns = (agents: readonly string[], turns: ReadonlySet<string>) =>
  new Map(
    agents.flatMap((agent) => {
      const turn = [...turns].filter((candidate) => candidate.startsWith(agent)).at(-1);
      return turn ? [[agent, turn] as const] : [];
    }),
  );

export function fullReads(subject: Subject): Read[] {
  return [
    ...taskReads(subject),
    ...turnReads(subject),
    ...messageReads(subject),
    ...deliveryReads(subject),
    ...keyReads(subject),
  ];
}

function taskReads(subject: Subject): Read[] {
  const { mailbox, agents, tasks, turns, messages } = subject;
  const { reads, add } = reader();
  add("unresolvedDeliveries", "", () => mailbox.unresolvedDeliveries());
  add("queuedPositions", "order", () => [...mailbox.queuedPositions().keys()]);
  add("listActiveQueues", "all", () => mailbox.listActiveQueues([...agents, ...agents, "nobody"], new Map()));
  add("listActiveQueues", "failed", () => mailbox.listActiveQueues(agents, failedTurns(agents, turns)));
  for (const agent of agents) {
    add("conversationMessages", `${agent} limit`, () =>
      mailbox.conversationMessages(agent, { limit: 2 }).map(({ id }) => id),
    );
    add("conversationMessages", `${agent} zero`, () =>
      mailbox.conversationMessages(agent, { limit: 0, fromCreatedAt: "2000" }).map(({ id }) => id),
    );
    add("conversationMessages", `${agent} from`, () =>
      mailbox.conversationMessages(agent, { fromCreatedAt: "2099" }).map(({ id }) => id),
    );
    for (const lane of lanesOf(subject)) {
      add("startingDeliveryForAgent", `${agent} ${lane}`, () => mailbox.startingDeliveryForAgent(agent, lane));
      add("startingDeliveriesForAgent", `${agent} ${lane}`, () => mailbox.startingDeliveriesForAgent(agent, lane));
      add("teammateStillWorks", `${agent} ${lane}`, () => mailbox.teammateStillWorks(agent, lane));
      add("awaitsTeammate", `${agent} ${lane}`, () => mailbox.awaitsTeammate(agent, lane, null));
      add("awaitsTeammate", `${agent} ${lane} no turns`, () => mailbox.awaitsTeammate(agent, lane, new Set()));
      for (const turn of turns)
        add("awaitsTeammate", `${agent} ${lane} ${turn}`, () => mailbox.awaitsTeammate(agent, lane, new Set([turn])));
    }
    for (const task of tasks) {
      add("queuedTaskMessages", `${agent} ${task}`, () => mailbox.queuedTaskMessages(agent, task));
      add("queuedTaskMessages", `${agent} ${task} own`, () =>
        mailbox.queuedTaskMessages(agent, task, { teammateAnswers: false }),
      );
      add("taskBusy", `${agent} ${task}`, () => mailbox.taskBusy(agent, task));
      add("taskAwaitsAgent", `${agent} ${task}`, () => mailbox.taskAwaitsAgent(agent, task));
      add("taskAwaitsTeammate", `${agent} ${task}`, () => mailbox.taskAwaitsTeammate(agent, task));
      add("taskStillWorks", `${agent} ${task}`, () => mailbox.taskStillWorks(agent, task));
      add("requestsHeldByTask", `${agent} ${task}`, () => mailbox.requestsHeldByTask(agent, task));
      add("openRequestsHeldByTask", `${agent} ${task}`, () => mailbox.openRequestsHeldByTask(agent, task));
      add("requestsLeftByTask", `${agent} ${task}`, () => mailbox.requestsLeftByTask(agent, task));
    }
    for (const [alias, id] of messages) {
      add("heldByTask", `${agent} ${alias}`, () => mailbox.heldByTask(agent, id));
      if (tasks.size > 0) add("heldByTask", `${agent} ${alias} except`, () => mailbox.heldByTask(agent, id, tasks));
    }
  }
  return reads;
}

function turnReads({ mailbox, agents, turns, messages }: Subject): Read[] {
  const { reads, add } = reader();
  for (const turn of turns) {
    add("findDeliveryByTurn", turn, () => mailbox.findDeliveryByTurn(turn));
    for (const agent of agents) {
      const key = `${agent} ${turn}`;
      add("deliveryForProviderMessage", key, () => mailbox.deliveryForProviderMessage(agent, turn)?.delivery.id);
      add("openTeammateRequestIds", key, () => mailbox.openTeammateRequestIds(agent, turn));
      add("answersMessagingRequest", key, () => mailbox.answersMessagingRequest(agent, turn));
      add("messagingRequestOrigin", key, () => mailbox.messagingRequestOrigin(agent, turn));
      add("turnServesExternalChat", key, () => mailbox.turnServesExternalChat(agent, turn));
      add("findDeliveriesByTurn", key, () => idsOf(mailbox.findDeliveriesByTurn(agent, turn)));
      add("failedDeliveriesOfTurn", key, () => idsOf(mailbox.failedDeliveriesOfTurn(agent, turn)));
      add("completedDeliveriesOfTurn", key, () => idsOf(mailbox.completedDeliveriesOfTurn(agent, turn)));
      add("sentFromTurn", key, () => mailbox.sentFromTurn(agent, turn));
      add("hasRequestFromTurn", key, () => mailbox.hasRequestFromTurn(agent, turn));
      for (const teammate of agents) {
        const held = new Set(mailbox.openTeammateRequestIds(agent, turn));
        const choices = { false: new Set<string>(), true: held, all: new Set(messages.values()) };
        for (const [choice, requests] of Object.entries(choices)) {
          if (choice === "true" && held.size === 0) continue;
          const name = `${key} ${teammate} ${choice}`;
          add("hasAgentMessageFromTurnTo", name, () =>
            mailbox.hasAgentMessageFromTurnTo(agent, turn, teammate, requests),
          );
          add("hasAgentReplyOrRequestFromTurnTo", name, () =>
            mailbox.hasAgentReplyOrRequestFromTurnTo(agent, turn, teammate, requests),
          );
        }
        for (const [alias, id] of messages)
          if (agent !== teammate)
            add("hasReplyFromTurn", `${key} ${alias} ${teammate}`, () =>
              mailbox.hasReplyFromTurn(agent, turn, id, teammate),
            );
      }
    }
  }
  return reads;
}

function messageReads({ mailbox, agents, messages }: Subject): Read[] {
  const { reads, add } = reader();
  for (const [alias, id] of [...messages, ["unknown", "no-message"] as const]) {
    add("unansweredRecipients", alias, () => mailbox.unansweredRecipients(id));
    add("chainOriginAgentId", alias, () => mailbox.chainOriginAgentId(id));
    add("replyReferenceMessageId", alias, () => mailbox.replyReferenceMessageId(id));
    add("expectsReply", alias, () => mailbox.expectsReply(id));
    add("senderMember", alias, () => mailbox.senderMember(id));
    add("requesterIds", alias, () => mailbox.requesterIds(id));
    add("heldRequestIdsOf", alias, () => mailbox.heldRequestIdsOf(id));
    add("requestSenderAgentId", alias, () => mailbox.requestSenderAgentId(id));
    for (const agent of agents) {
      const key = `${agent} ${alias}`;
      add("sideThreadWaitsFor", key, () => mailbox.sideThreadWaitsFor(agent, id));
      add("stillWorkingRecipients", key, () => mailbox.stillWorkingRecipients(agent, id));
      add("answersRequestOf", key, () => mailbox.answersRequestOf(agent, id));
      add("userRequestOfReply", key, () => mailbox.userRequestOfReply(agent, id)?.delivery.id);
      add("hasReplyFrom", key, () => mailbox.hasReplyFrom(agent, id));
      add("deliveryForMessage", key, () => mailbox.deliveryForMessage(id, agent)?.delivery.id);
      add("deliveryForProviderMessage", key, () => mailbox.deliveryForProviderMessage(agent, id)?.delivery.id);
      add("routineDeliveryOfRequest", key, () => mailbox.routineDeliveryOfRequest(agent, id)?.delivery.id);
      add("reactionFor", key, () => mailbox.reactionFor(agent, id));
      for (const teammate of agents) {
        add("reactionFor", `${key} by ${teammate}`, () =>
          mailbox.reactionFor(agent, id, { kind: "agent", agentId: teammate }),
        );
        add("isFirstRequestSinceAsked", `${key} ${teammate}`, () =>
          mailbox.isFirstRequestSinceAsked(agent, teammate, id),
        );
        add("answerTaskId", `${key} ${teammate}`, () => mailbox.answerTaskId(agent, id, [teammate]));
      }
      add("answerTaskId", `${key} all`, () => mailbox.answerTaskId(agent, id, agents));
      add("answerTaskId", `${key} nobody`, () => mailbox.answerTaskId(agent, id, []));
      add("answerReturn", key, () => mailbox.answerReturn([id], [agent]));
    }
  }
  return reads;
}

function deliveryReads({ mailbox, deliveries, messages, agents }: Subject): Read[] {
  const { reads, add } = reader();
  for (const [alias, id] of [...deliveries, ["unknown", "no-delivery"] as const]) {
    add("getDelivery", alias, () => mailbox.getDelivery(id));
    add("taskIdForDelivery", alias, () => mailbox.taskIdForDelivery(id));
    add("messagingOrigin", alias, () => mailbox.messagingOrigin(id));
    add("isWelcomeDelivery", alias, () => mailbox.isWelcomeDelivery(id));
    add("isAgentSetupDelivery", alias, () => mailbox.isAgentSetupDelivery(id));
    add("laneIdForDelivery", alias, () => mailbox.laneIdForDelivery(id));
    add("repliesToStartWith", alias, () => idsOf(mailbox.repliesToStartWith(id)));
    add("userMessagesToStartWith", alias, () => idsOf(mailbox.userMessagesToStartWith(id)));
    add("ownTaskReportsToStartWith", alias, () => idsOf(mailbox.ownTaskReportsToStartWith(id)));
    add("planContinuationsToStartWith", alias, () => idsOf(mailbox.planContinuationsToStartWith(id)));
    add("joinsRunningTurn", alias, () => mailbox.joinsRunningTurn(id));
    add("steeredIntoOtherWork", alias, () => mailbox.steeredIntoOtherWork(id));
    add("hasOwnReplyFrom", alias, () => mailbox.hasOwnReplyFrom(id));
    add("answersHandledRequest", alias, () => mailbox.answersHandledRequest(id));
    add("hasSentResultFor", alias, () => mailbox.hasSentResultFor(id));
    add("routineRunTurns", alias, () => mailbox.routineRunTurns(id));
    add("replyReferenceMessageId", `delivery ${alias}`, () => mailbox.replyReferenceMessageId(id));
    for (const agent of agents)
      add(
        "deliveryForProviderMessage",
        `${agent} delivery ${alias}`,
        () => mailbox.deliveryForProviderMessage(agent, id)?.delivery.id,
      );
    const delivery = mailbox.getDelivery(id)?.delivery;
    if (!delivery || !messages.size) continue;
    add("followsUpOwnAnswer", alias, () => mailbox.followsUpOwnAnswer(delivery));
    add("ownRequestOfResult", alias, () => mailbox.ownRequestOfResult(delivery));
    add("outgoingRequestStatus", alias, () => mailbox.outgoingRequestStatus(delivery, true));
    add("outgoingRequestStatus", `${alias} no reply`, () => mailbox.outgoingRequestStatus(delivery, false));
  }
  return reads;
}

function keyReads({ mailbox, keys }: Subject): Read[] {
  const { reads, add } = reader();
  for (const key of [...keys, "unknown", ""]) {
    add("receiptForKey", key, () => mailbox.receiptForKey(key));
    add("taskIdForKey", key, () => mailbox.taskIdForKey(key));
    add("deliveryForKey", key, () => mailbox.deliveryForKey(key)?.delivery.id);
  }
  return reads;
}
