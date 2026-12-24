import { type DynamicRecord } from "@openbot/contracts/runtime-values";
export type BridgeValue = boolean | number | string | null | DynamicRecord | readonly BridgeValue[];
export declare function bridgeValue(payload: DynamicRecord): BridgeValue;
