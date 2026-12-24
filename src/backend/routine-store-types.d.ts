import type * as n0 from "@openbot/contracts/ipc";
import * as n1 from "@openbot/contracts/ipc-events";
import type { NativeRecord } from "./native-protocol-types";
import * as n3 from "./webhook-trigger";
export type RoutineTables = NativeRecord<"RoutineTables", [n1.EventRoutineOwner["kind"]]>;
export interface OwnedRoutine extends n0.RoutineFields {
  ownerId: string;
}
export type RoutineRunStart = "scheduled" | n0.RoutineRunSource;
export type ImportedRoutineRun = NativeRecord<"ImportedRoutineRun", [n0.RoutineRunSource, n0.RoutineRunStatus]>;
export interface OwnedRoutineRun extends n0.RoutineRunFields {
  ownerId: string;
  handleId: string | null;
}
export type DueRoutine = NativeRecord<"DueRoutine", [OwnedRoutine, n0.RoutineSchedule]>;
export type RoutineInputFields = NativeRecord<
  "RoutineInputFields",
  [n0.RoutineSchedule, n0.RoutineLimitPolicy, n0.RoutineMissedPolicy, n0.RoutineRunPlace]
>;
export type RoutineUpdateFields = NativeRecord<
  "RoutineUpdateFields",
  [n0.RoutineSchedule, n0.RoutineLimitPolicy, n0.RoutineMissedPolicy, n0.RoutineRunPlace]
>;
export type RoutineWebhookFields = NativeRecord<"RoutineWebhookFields", [n1.EventFilter]>;
export type RoutineRecordTrigger =
  | ({ kind: "schedule" } & OwnedRoutine["trigger"])
  | ({ kind: "webhook" } & RoutineWebhookFields);
export interface OwnedRoutineRecord extends Omit<OwnedRoutine, "trigger"> {
  trigger: RoutineRecordTrigger;
}
export type RoutineRecordInput = NativeRecord<
  "RoutineRecordInput",
  [n0.RoutineLimitPolicy, n0.RoutineMissedPolicy, n0.RoutineRunPlace, n0.RoutineSchedule, n1.EventFilter]
>;
export type ReceivedWebhookEvent = NativeRecord<"ReceivedWebhookEvent", [n1.EventJsonValue, n3.WebhookEventFile]>;
export type WebhookReceiveResult<Run = OwnedRoutineRun> =
  | { kind: "started"; run: Run }
  | { kind: "ignored"; reason: "event-type" | "filter" | "inactive" }
  | { kind: "duplicate" }
  | { kind: "gone" }
  | { kind: "too-large" };
export interface RoutineHoldWindow {
  since: Date;
  until: Date;
  restart?: boolean | undefined;
}
export type RunSource = Pick<OwnedRoutine, "id" | "ownerId" | "name" | "instruction">;
export type SkippedRunRows = NativeRecord<"SkippedRunRows">;
