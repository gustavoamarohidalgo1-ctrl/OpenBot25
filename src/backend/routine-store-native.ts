import * as contract from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  attemptNative,
  nativeDocument,
  nativeInlineAdapter,
  requireNative,
  requireTruthyNative,
} from "./native-request";
import type { RoutineFieldsTablesNative } from "./routine-store-native-types";

export const { decode, required, select } = nativeInlineAdapter("routine-store", "openbot_native_routine_store_v1");

export const routineFieldsNative = (row: DynamicRecord, tables: RoutineFieldsTablesNative) =>
  requireNative(
    decode("routineFieldsNative", {
      op: "fields",
      row,
      ownerColumn: tables.ownerColumn,
      hasRunIn: tables.runInColumn,
      hasCheckScript: tables.checkScriptColumn,
      limitPolicies: contract.ROUTINE_LIMIT_POLICIES,
      missedPolicies: contract.ROUTINE_MISSED_POLICIES,
      runPlaces: contract.ROUTINE_RUN_PLACES,
      checkScriptLimit: contract.ROUTINE_CHECK_SCRIPT_NAME_LIMIT,
    }),
  );

export function routineScheduleTriggerNative(row: DynamicRecord, routineId: string) {
  const schedule: unknown = attemptNative(() => JSON.parse(String(row.schedule_json)));
  const request = { op: "scheduleTrigger", row, routineId, schedule };
  const trigger = contract.isRoutineSchedule(schedule) ? select("record", request, "trigger") : undefined;
  return requireTruthyNative(nativeDocument<contract.RoutineTrigger>("object", JSON.stringify(trigger)));
}
