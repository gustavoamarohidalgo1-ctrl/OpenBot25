import type { RoutineSchedule } from "@openbot/contracts/ipc";
import * as shared from "@openbot/team-client/routine-schedule";
import { createNativeRequest, requireNative } from "./native-request";

export const callNativeRecord = createNativeRequest("openbot_routine_schedule", "utf8_growing");
const { select, shape } = callNativeRecord;

const MINUTE_MS = 60_000;
const DAY_MS = 86_400_000;
const WINDOW_START_MS = Date.UTC(2015, 0, 1);
const WINDOW_END_MS = Date.UTC(Math.max(2040, new Date().getUTCFullYear() + 20), 0, 1);
const WINDOW_MARGIN_MS = 6 * DAY_MS;
const SEARCH_MS = 1834 * DAY_MS;

const zones = new Map<string, object>();

function zoneFor(timezone: string): object {
  const known = zones.get(timezone);
  if (known) return known;
  const { format } = new Intl.DateTimeFormat("sv-SE", {
    timeZone: timezone,
    dateStyle: "short",
    timeStyle: "short",
  });
  const offsetAt = (at: number) =>
    Date.parse(`${format(at).replace(" ", "T")}Z`) - Math.floor(at / MINUTE_MS) * MINUTE_MS;
  const transitions: Array<[number, number]> = [];
  function search(from: number, to: number): void {
    const offset = offsetAt(to);
    if (offset === offsetAt(from)) return;
    if (to - from <= MINUTE_MS) {
      transitions.push([to, offset]);
      return;
    }
    const middle = from + Math.ceil((to - from) / 2 / MINUTE_MS) * MINUTE_MS;
    search(from, middle);
    search(middle, to);
  }
  for (let at = WINDOW_START_MS; at < WINDOW_END_MS; at += DAY_MS) {
    search(at, Math.min(at + DAY_MS, WINDOW_END_MS - MINUTE_MS));
  }
  const zone = {
    windowStartMs: WINDOW_START_MS,
    windowEndMs: WINDOW_END_MS,
    baseOffsetMs: offsetAt(WINDOW_START_MS),
    transitions,
  };
  zones.set(timezone, zone);
  return zone;
}

function scheduleRequest(op: string, schedule: RoutineSchedule, timezone: string, from: number, to: number) {
  if (!(from >= WINDOW_START_MS + WINDOW_MARGIN_MS && to <= WINDOW_END_MS - WINDOW_MARGIN_MS)) {
    throw new Error("outside window");
  }
  return { op, schedule, ...zoneFor(timezone) };
}

function requiredDate(request: object, reportScheduleError: () => Date): Date {
  const nextMs = select("finite", request, "nextMs");
  if (nextMs === undefined) reportScheduleError();
  return new Date(requireNative(nextMs));
}

const nextOccurrence =
  (op: string, sharedNext: typeof shared.nextRoutineOccurrence) =>
  (schedule: RoutineSchedule, timezone: string, after: Date): Date => {
    const afterMs = after.getTime();
    const request = { ...scheduleRequest(op, schedule, timezone, afterMs, afterMs + SEARCH_MS), afterMs };
    return requiredDate(request, () => sharedNext(schedule, timezone, after));
  };

export const nextRoutineOccurrenceNative = nextOccurrence("next", shared.nextRoutineOccurrence);
export const nextValidRoutineOccurrenceNative = nextOccurrence("nextValid", shared.nextValidRoutineOccurrence);

export function routineOnceInstantNative(
  schedule: Extract<RoutineSchedule, { kind: "once" }>,
  timezone: string,
): Date {
  const guessMs = Date.parse(`${schedule.date}T${schedule.time}Z`);
  return requiredDate(scheduleRequest("onceInstant", schedule, timezone, guessMs, guessMs), () =>
    shared.routineOnceInstant(schedule, timezone),
  );
}

function rangeRequest(op: string, schedule: RoutineSchedule, timezone: string, from: Date, now: Date) {
  const fromMs = from.getTime();
  const nowMs = now.getTime();
  const last = Math.max(fromMs, nowMs) + SEARCH_MS;
  return { ...scheduleRequest(op, schedule, timezone, Math.min(fromMs, nowMs), last), fromMs, nowMs };
}

export const missedOccurrencesNative = (
  schedule: RoutineSchedule,
  timezone: string,
  first: Date,
  now: Date,
  limit: number,
) =>
  requireNative(
    shape(
      { ...rangeRequest("missed", schedule, timezone, first, now), limit },
      {
        missedCount: "number",
        missedPreviousMs: "nullableNumber",
        missedLastMs: "number",
        missedNextMs: "number",
        missedTruncated: "boolean",
      },
      "",
    ),
  );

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
