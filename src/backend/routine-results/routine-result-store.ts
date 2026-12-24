import type {
  RoutineResultDelivery,
  RoutineResultDeliveryReason,
  RoutineResultDestination,
} from "@openbot/contracts/ipc";
import type { OpenBotDatabase } from "../openbot-database";
import { databaseMethods } from "../rust-stores";
import type { RoutineResultOutgoing, RoutineResultPendingRun } from "./routine-result-store-types";

export type { RoutineResultOutgoing, RoutineResultPendingRun } from "./routine-result-store-types";

export interface RoutineResultStore {
  routineOwner(routineId: string): string | null;
  destination(routineId: string): RoutineResultDestination | null;
  setDestination(
    routineId: string,
    destination: RoutineResultDestination | null,
    now?: string,
  ): RoutineResultDestination | null;
  runsWithoutDelivery(since: string): RoutineResultPendingRun[];
  createDelivery(run: RoutineResultPendingRun, text: string | null, now?: string): void;
  due(now: string): RoutineResultOutgoing[];
  nextAttemptAt(): string | null;
  claim(runId: string, now?: string): boolean;
  markSent(runId: string, now?: string): void;
  retryAt(runId: string, nextAttemptAt: string, now?: string): void;
  end(runId: string, status: "failed" | "uncertain", reason: RoutineResultDeliveryReason, now?: string): void;
  interruptSending(now?: string): string[];
  deliveries(routineId: string): RoutineResultDelivery[];
  deliveryOwner(runId: string): string | null;
  resend(runId: string, now?: string): boolean;
}

export const routineResultStore = (database: OpenBotDatabase): RoutineResultStore =>
  databaseMethods("routines", database, "results");
