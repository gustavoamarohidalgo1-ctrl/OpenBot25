import * as n0 from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { RoutineInputError } from "@openbot/team-client/routine-schedule";
import { nativeAdapter, requireNative } from "../native-request";
import type { OpenBotToolResponse } from "./routine-tools-types";

export type { OpenBotToolResponse } from "./routine-tools-types";

const LIST_INSTRUCTION_PREVIEW = 1000;
const MINIMUM_MINUTES = n0.ROUTINE_MINIMUM_INTERVAL_MINUTES;
const callNative = nativeAdapter("agent/routine-tools");
export const routineOperations = callNative.required;

export function routineToolArguments(value: unknown, allowedKeys: readonly string[]): DynamicRecord {
  if (!isDynamicRecord(value)) throw new RoutineInputError("Routine tool arguments are required.");
  const result = routineOperations.toolArguments(true, Object.keys(value), [...allowedKeys]);
  if (result.kind === "unexpected") throw new RoutineInputError(`Unexpected routine argument: ${result.key}.`);
  return value;
}

export function routineToolString(value: unknown, field: string, limit: number, requiredMessage: string): string {
  const text = isString(value) ? value : "";
  const { kind } = requireNative(callNative({ op: "routineToolString", isString: true, value: text, limit }));
  if (kind === "ok") return text;
  throw new RoutineInputError(kind === "required" ? requiredMessage : `${field} is too long.`);
}

export function routineToolPolicies({ limitPolicy, missedPolicy }: DynamicRecord) {
  const { kind, ...policies } = requireNative(
    callNative.decode("routineToolPoliciesNative", {
      op: "toolPolicies",
      limitPolicyPresent: limitPolicy !== undefined,
      limitPolicyIsString: isString(limitPolicy),
      limitPolicyValue: isString(limitPolicy) ? limitPolicy : "",
      missedPolicyPresent: missedPolicy !== undefined,
      missedPolicyIsString: isString(missedPolicy),
      missedPolicyValue: isString(missedPolicy) ? missedPolicy : "",
      limitValues: n0.ROUTINE_LIMIT_POLICIES,
      missedValues: n0.ROUTINE_MISSED_POLICIES,
    }),
  );
  if (kind === "badLimit")
    throw new RoutineInputError(`limitPolicy must be one of: ${n0.ROUTINE_LIMIT_POLICIES.join(", ")}.`);
  if (kind === "badMissed")
    throw new RoutineInputError(`missedPolicy must be one of: ${n0.ROUTINE_MISSED_POLICIES.join(", ")}.`);
  return policies;
}

export function routineToolSchedule(schedule: unknown): n0.RoutineSchedule {
  if (!n0.isRoutineSchedule(schedule))
    throw new RoutineInputError(sourceText("error.backend.routineScheduleInvalid"));
  const time = schedule.kind === "advanced" ? schedule.time : null;
  const every = schedule.kind === "interval" ? schedule : time?.kind === "every" ? time : null;
  const { kind } = requireNative(
    callNative({
      op: "scheduleDecision",
      valid: true,
      minimum: MINIMUM_MINUTES,
      scheduleKind: schedule.kind,
      timeKind: time?.kind ?? "",
      amount: every?.amount,
      unit: every?.unit,
      timeAmount: every?.amount,
      timeUnit: every?.unit,
    }),
  );
  if (kind === "ok") return structuredClone(schedule);
  const other = kind === "tooSmallInterval" ? "a daily, weekly, or cron schedule" : "a fixed time";
  throw new RoutineInputError(
    `Routine intervals must be at least ${MINIMUM_MINUTES} minutes. Use ${MINIMUM_MINUTES} minutes or more, or ${other}.`,
  );
}

export function localTimezone(): string {
  let timezone = "";
  try {
    timezone = Intl.DateTimeFormat().resolvedOptions().timeZone || "";
  } catch {}
  return routineOperations.localTimezoneNative(timezone);
}

export const ROUTINE_LIST_TRUNCATION_NOTE =
  "A routine with instructionTruncated shows only the start of its instruction. Before you change that instruction, call list_routines with its routineId to get the full text: instruction in update_routine replaces the full saved text.";

export function routineListInstruction(instruction: string) {
  const result = routineOperations.listInstruction(instruction, LIST_INSTRUCTION_PREVIEW);
  return result.truncated
    ? {
        instruction: result.instruction,
        instructionTruncated: true,
        instructionLength: result.instructionLength,
      }
    : { instruction: result.instruction };
}

const toolResponse = (success: boolean, value: unknown): OpenBotToolResponse => ({
  success,
  contentItems: [{ type: "inputText", text: JSON.stringify(value) }],
});
export const openBotToolResult = (value: unknown) => toolResponse(true, value);
export const openBotToolFailure = (message: string, details?: Readonly<Record<string, number>>) =>
  toolResponse(false, { ...details, error: message });
