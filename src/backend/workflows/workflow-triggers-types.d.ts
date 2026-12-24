// biome-ignore-all format assist/source/organizeImports: compact token layout
import {Effect } from "effect";import type { NativeRecord } from "../native-protocol-types";import type {WorkflowStore } from "./workflow-store";
export type ScheduledWorkflowStart = NativeRecord<"ScheduledWorkflowStart"> & {
  readonly occurrence?: {
    readonly dueAt: string;
    readonly advance: () => boolean;
  };
};
export interface WorkflowTriggersOptions {store : WorkflowStore ;timezone : () => string ;start : (start : ScheduledWorkflowStart ) => Effect .Effect <void , {readonly cause : unknown } >;changed : (workflowId : string ) => void ;}
