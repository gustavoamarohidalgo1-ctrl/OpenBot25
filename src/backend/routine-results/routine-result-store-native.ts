import * as results from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter, requireNative } from "../native-request";
import type { RoutineResultOutgoing, RoutineResultPendingRun } from "./routine-result-store-types";

const PLATFORMS = results.MESSAGING_PLATFORMS;
const native = nativeInlineAdapter(
  "routine-results/routine-result-store",
  "openbot_native_routine_result_store_v1",
);

export const routineResultDestinationNative = (row: DynamicRecord) => native.required.destination(row, PLATFORMS);

export const routineResultDeliveryNative = (row: DynamicRecord) =>
  native.required.delivery(
    row,
    PLATFORMS,
    results.ROUTINE_RESULT_DELIVERY_STATUSES,
    results.ROUTINE_RESULT_DELIVERY_REASONS,
  );

export const routineResultPendingRunNative = (row: DynamicRecord): RoutineResultPendingRun =>
  requireNative(native.decode("routineResultPendingRunNative", { op: "pendingRun", row, platforms: PLATFORMS }));

export const routineResultOutgoingNative = (row: DynamicRecord): RoutineResultOutgoing =>
  requireNative(native.decode("routineResultOutgoingNative", { op: "outgoing", row, platforms: PLATFORMS }));
