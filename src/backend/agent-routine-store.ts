import type {
  CreateRoutineInput,
  Routine,
  RoutineRun,
  RoutineRunStatus,
  UpdateRoutineInput,
} from "@openbot/contracts/ipc";
import type { OpenBotDatabase } from "./openbot-database";
import {
  type DueRoutine,
  type ImportedRoutineRun,
  type ReceivedWebhookEvent,
  type RoutineRunStart,
  type RoutineStore,
  routineMethods,
  type SkippedRunRows,
  type WebhookReceiveResult,
} from "./routine-store";

export interface AgentRoutineStore extends RoutineStore {
  list(agentId: string): Routine[];
  get(agentId: string, routineId: string): Routine | null;
  duplicate(fromAgentId: string, toAgentId: string, now?: Date): Array<[routineId: string, copy: Routine]>;
  create(input: CreateRoutineInput, now?: Date): Routine;
  update(input: UpdateRoutineInput, now?: Date): Routine;
  pauseForAgentsHiddenBeforeWork(agentIds: readonly string[], now?: Date): string[];
  importRuns(agentId: string, routineId: string, runs: readonly ImportedRoutineRun[]): string[];
  listRuns(agentId: string, routineId: string, limit?: number, withSkipped?: boolean): RoutineRun[];
  pendingRuns(): RoutineRun[];
  activeRuns(agentId: string, routineId: string): RoutineRun[];
  due(now?: Date, excludedAgentIds?: readonly string[]): Array<DueRoutine<Routine>>;
  createRun(
    routine: Pick<Routine, "id" | "agentId" | "name" | "instruction">,
    triggerId: string | null,
    start: RoutineRunStart,
    scheduledFor: string,
  ): RoutineRun;
  skipOccurrences(routine: Routine, due: Date, scheduledFor: Date, nextRunAt: Date, reason: string): void;
  receiveWebhook(agentId: string, routineId: string, event: ReceivedWebhookEvent): WebhookReceiveResult<RoutineRun>;
  attachDelivery(runId: string, deliveryId: string): RoutineRun;
  updateRunStatus(runId: string, status: RoutineRunStatus, error?: string | null): RoutineRun;
  skippedBefore(run: RoutineRun): SkippedRunRows;
  runForDelivery(deliveryId: string): RoutineRun | null;
  run(runId: string): RoutineRun | null;
}

export const agentRoutineStore = (database: OpenBotDatabase): AgentRoutineStore => routineMethods("agent", database);
