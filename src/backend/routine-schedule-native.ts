import type { RoutineSchedule } from "@openbot/contracts/ipc";
import * as shared from "@openbot/team-client/routine-schedule";
import { createNativeRequest, requireNative } from "./native-request";
import { timeZoneOffsets, WINDOW_END_MS, WINDOW_START_MS } from "./time-zone-offsets";

export const callNativeRecord = createNativeRequest("openbot_routine_schedule", "utf8_growing");
const { select, shape } = callNativeRecord;

const DAY_MS = 86_400_000;
const WINDOW_MARGIN_MS = 6 * DAY_MS;
const SEARCH_MS = 1834 * DAY_MS;

function scheduleRequest(op: string, schedule: RoutineSchedule, timezone: string, from: number, to: number) {
  if (!(from >= WINDOW_START_MS + WINDOW_MARGIN_MS && to <= WINDOW_END_MS - WINDOW_MARGIN_MS)) {
    throw new Error("outside window");
  }
  return { op, schedule, ...timeZoneOffsets(timezone) };
}

export function nextValidRoutineOccurrenceNative(schedule: RoutineSchedule, timezone: string, after: Date): Date {
  const afterMs = after.getTime();
  const request = {
    ...scheduleRequest("nextValid", schedule, timezone, afterMs, afterMs + SEARCH_MS),
    afterMs,
  };
  const nextMs = select("finite", request, "nextMs");
  if (nextMs === undefined) shared.nextValidRoutineOccurrence(schedule, timezone, after);
  return new Date(requireNative(nextMs));
}

function rangeRequest(op: string, schedule: RoutineSchedule, timezone: string, from: Date, now: Date) {
  const fromMs = from.getTime();
  const nowMs = now.getTime();
  const last = Math.max(fromMs, nowMs) + SEARCH_MS;
  return { ...scheduleRequest(op, schedule, timezone, Math.min(fromMs, nowMs), last), fromMs, nowMs };
}

export function collapseMissedOccurrencesNative(schedule: RoutineSchedule, timezone: string, from: Date, now: Date) {
  const request = rangeRequest("collapse", schedule, timezone, from, now);
  const result = requireNative(shape(request, { scheduledForMs: "finite", nextMs: "finite" }, ""));
  return { scheduledFor: new Date(result.scheduledForMs), nextRunAt: new Date(result.nextMs) };
}

export function upcomingOccurrencesNative(
  schedule: RoutineSchedule,
  timezone: string,
  from: Date,
  windowMs: number,
  limit: number,
): Date[] {
  const fromMs = from.getTime();
  const request = scheduleRequest("upcomingOccurrences", schedule, timezone, fromMs, fromMs + windowMs);
  const occurrences = select("numbers", { ...request, fromMs, windowMs, limit }, "occurrences");
  return requireNative(occurrences).map((instant) => new Date(instant));
}

export const prepareWorkflowSchedulesNative = (graph: unknown, anySchedule: boolean, prepared: readonly object[]) =>
  callNativeRecord.select("text", { op: "prepareSchedules", graph, anySchedule, prepared });
