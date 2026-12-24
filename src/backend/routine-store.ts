import type { RoutinePausedByRun, RoutineSchedule } from "@openbot/contracts/ipc";
import { RoutineInputError } from "@openbot/team-client/routine-schedule";
import type { OpenBotDatabase } from "./openbot-database";
import type { OwnedRoutineRecord, RoutineHoldWindow, RoutineRecordInput } from "./routine-store-types";
import { databaseMethods, setRefusalError } from "./rust-stores";

export type {
  ImportedRoutineRun,
  OwnedRoutine,
  OwnedRoutineRecord,
  OwnedRoutineRun,
  ReceivedWebhookEvent,
  RoutineHoldWindow,
  RoutineRecordInput,
  RoutineRunStart,
  SkippedRunRows,
  WebhookReceiveResult,
} from "./routine-store-types";

export const ROUTINE_HOLD_RESTART_LIMIT_MS = 30 * 60_000;

export function routineHoldUntilStart(
  held: RoutineHoldWindow | undefined,
  startedAt: Date,
): RoutineHoldWindow | undefined {
  const stoppedMs = held?.restart ? startedAt.getTime() - held.until.getTime() : 0;
  if (!held || stoppedMs <= 0 || stoppedMs > ROUTINE_HOLD_RESTART_LIMIT_MS) return held;
  return { since: held.since, until: startedAt, restart: true };
}

export interface DueRoutine<Routine> {
  routine: Routine;
  triggerId: string;
  nextRunAt: string;
  schedule: RoutineSchedule;
}

export interface RoutineStore {
  listRecords(ownerId: string): OwnedRoutineRecord[];
  getRecord(ownerId: string, routineId: string): OwnedRoutineRecord | null;
  saveRecord(ownerId: string, routineId: string | undefined, input: RoutineRecordInput, now?: Date): OwnedRoutineRecord;
  delete(ownerId: string, routineId: string): void;
  nextDueAt(excludedOwnerIds?: readonly string[]): string | null;
  advanceTrigger(routineId: string, triggerId: string, nextRunAt: string): void;
  skipMissed(now?: Date, held?: RoutineHoldWindow): void;
  markPausedByRun(routineId: string, pausedByRun: RoutinePausedByRun): void;
  completeTrigger(routineId: string, triggerId: string, now?: Date): void;
}

setRefusalError("routineInput", (text) => new RoutineInputError(text));
setRefusalError("timeZone", (text) => new RangeError(text));

export const routineMethods = <Methods extends object>(
  kind: "agent" | "channel" | "webhooks",
  database: Pick<OpenBotDatabase, "connection">,
): Methods => databaseMethods("routines", database, kind);
