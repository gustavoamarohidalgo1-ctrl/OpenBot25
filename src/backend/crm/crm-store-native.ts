import type { CrmMethod } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../native-protocol-types";
import { createNativeRequest, nativeAdapter, requireNative } from "../native-request";

export const { select } = createNativeRequest("openbot_crm_dates", "utf8_growing");
export const operations = nativeAdapter("crm/crm-store").required;

export const crmEncodeCursorJsonNative = (key: readonly [string, string | number]) =>
  requireNative(select("text", { op: "encodeCursor", key }, "json"));

export const crmSql = (op: string, fields?: object) => requireNative(select("text", { op, ...fields }, "text"));

export type CrmPlanAction =
  | { kind: "allocateId"; into: string }
  | { kind: "nextNumber"; name: "customer" | "payment"; into: string }
  | { kind: "mutation"; name: string; fragments: string[]; args: unknown[]; changesInto?: string }
  | { kind: "execMutation"; name: string }
  | {
      kind: "insertPayment";
      payment: NativeRecord<"CrmWriteInsertPaymentInput", [CrmMethod]>;
      appendNumberTo?: string;
    }
  | { kind: "record" | "log"; customerId: unknown; event: string; details: unknown }
  | { kind: "nextPlanPayment"; planId: string; paidMethod: CrmMethod | null };

export interface CrmWritePlan {
  readonly actions: readonly CrmPlanAction[];
  readonly vars?: DynamicRecord;
  readonly result?: unknown;
}
