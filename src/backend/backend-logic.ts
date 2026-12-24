import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { type BridgeValue, bridgeValue } from "./rust-backend";

export function backendLogicCall(op: string, fields: DynamicRecord = {}): BridgeValue {
  return bridgeValue({ op: `backendLogic.${op}`, ...fields });
}

export function backendLogicRecord(op: string, fields: DynamicRecord = {}): DynamicRecord {
  const value = backendLogicCall(op, fields);
  if (!isDynamicRecord(value)) {
    throw new Error("Native operation is unavailable.");
  }
  return value;
}

export function backendLogicString(op: string, fields: DynamicRecord = {}): string {
  const value = backendLogicCall(op, fields);
  if (!isString(value)) {
    throw new Error("Native operation is unavailable.");
  }
  return value;
}

export function backendLogicBool(op: string, fields: DynamicRecord = {}): boolean {
  return backendLogicCall(op, fields) === true;
}
