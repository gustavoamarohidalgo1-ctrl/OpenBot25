import type {
  ChannelRoutine,
  ChannelRoutineRun,
  ChannelRoutineRunStatus,
  CreateChannelRoutineInput,
  UpdateChannelRoutineInput,
} from "@openbot/contracts/ipc";
import type { OpenBotDatabase } from "./openbot-database";
import {
  type DueRoutine,
  type ImportedRoutineRun,
  type ReceivedWebhookEvent,
  type RoutineRunStart,
  type RoutineStore,
  routineMethods,
  type WebhookReceiveResult,
} from "./routine-store";

export interface ChannelRoutineStore extends RoutineStore {
  list(channelId: string): ChannelRoutine[];
  get(channelId: string, routineId: string): ChannelRoutine | null;
  create(input: CreateChannelRoutineInput, now?: Date): ChannelRoutine;
  update(input: UpdateChannelRoutineInput, now?: Date): ChannelRoutine;
  importRuns(channelId: string, routineId: string, runs: readonly ImportedRoutineRun[]): string[];
  listRuns(channelId: string, routineId: string, limit?: number, withSkipped?: boolean): ChannelRoutineRun[];
  pendingRuns(): ChannelRoutineRun[];
  activeRuns(channelId: string, routineId: string): ChannelRoutineRun[];
  due(now?: Date, excludedChannelIds?: readonly string[]): Array<DueRoutine<ChannelRoutine>>;
  createRun(
    routine: Pick<ChannelRoutine, "id" | "channelId" | "name" | "instruction">,
    triggerId: string | null,
    start: RoutineRunStart,
    scheduledFor: string,
  ): ChannelRoutineRun;
  receiveWebhook(
    channelId: string,
    routineId: string,
    event: ReceivedWebhookEvent,
  ): WebhookReceiveResult<ChannelRoutineRun>;
  skipOccurrences(routine: ChannelRoutine, due: Date, scheduledFor: Date, nextRunAt: Date, reason: string): void;
  attachRequest(runId: string, requestMessageId: string): ChannelRoutineRun;
  updateRunStatus(runId: string, status: ChannelRoutineRunStatus, error?: string | null): ChannelRoutineRun;
  openRuns(channelId: string): ChannelRoutineRun[];
  failedRunsForRequests(channelId: string, requestMessageIds: readonly string[]): ChannelRoutineRun[];
  channelsWithOpenRuns(): string[];
  runForRequest(requestMessageId: string): ChannelRoutineRun | null;
}

export const channelRoutineStore = (database: OpenBotDatabase): ChannelRoutineStore =>
  routineMethods("channel", database);
