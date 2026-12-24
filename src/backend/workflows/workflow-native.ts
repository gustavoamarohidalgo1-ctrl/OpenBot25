import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, nativeStringFilter } from "../native-request";

const project = nativeStringFilter("openbot_native_workflow_v1");

export const workflowProjection = (op: string, fields: DynamicRecord): DynamicRecord | undefined =>
  nativeDocument<DynamicRecord>("object", project(JSON.stringify({ op, fields })));
