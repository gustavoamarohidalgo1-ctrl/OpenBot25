import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeLibrary, requireNative } from "./native-request";

const callBridge = nativeLibrary("backend/bridge");

export type BridgeValue = boolean | number | string | null | DynamicRecord | readonly BridgeValue[];

export const bridgeValue = (payload: DynamicRecord): BridgeValue =>
  requireNative(callBridge.read<{ value?: BridgeValue }>("envelope", payload, "").value);
