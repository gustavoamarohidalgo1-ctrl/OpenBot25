import type {
  RoutineFlowLink,
  RoutineFlowPosition,
  RoutineFlowStep,
  RoutineFlowStepStatus,
} from "@openbot/contracts/ipc";
import type { OpenBotDatabase } from "../openbot-database";
import { databaseMethods, setRefusalError } from "../rust-stores";
import type { RoutineFlowRun } from "./routine-flow-store-types";

export type { RoutineFlowRun } from "./routine-flow-store-types";

export class RoutineFlowError extends Error {}

setRefusalError("routineFlow", (text) => new RoutineFlowError(text));

interface NewRoutineFlowStep {
  runId: string;
  agentId: string;
  input: string;
  status: RoutineFlowStepStatus;
  output?: string | null;
  error?: string | null;
}

export interface RoutineFlowStore {
  linksForRoutines(routineIds: readonly string[]): RoutineFlowLink[];
  link(linkId: string): RoutineFlowLink | null;
  updateLinkInstruction(linkId: string, instruction: string): RoutineFlowLink;
  routineOwner(routineId: string): string | null;
  routineIdsTouching(agentId: string): string[];
  createLink(
    ownerAgentId: string,
    input: { routineId: string; fromAgentId: string; toAgentId: string; instruction?: string },
    now?: string,
  ): RoutineFlowLink;
  deleteLink(linkId: string): RoutineFlowLink[];
  positions(canvasAgentId: string): RoutineFlowPosition[];
  savePosition(canvasAgentId: string, nodeKey: string, x: number, y: number, now?: string): void;
  removePosition(canvasAgentId: string, nodeKey: string): void;
  steps(runId: string): RoutineFlowStep[];
  stepForDelivery(deliveryId: string): RoutineFlowStep | null;
  runningSteps(): RoutineFlowStep[];
  addStep(input: NewRoutineFlowStep, now?: string): RoutineFlowStep | null;
  attachDelivery(stepId: string, deliveryId: string, now?: string): void;
  settleStep(
    stepId: string,
    status: Exclude<RoutineFlowStepStatus, "running">,
    output: string | null,
    error: string | null,
    now?: string,
  ): boolean;
  runIdsWithPendingHandoff(since: string): string[];
  endedRunsWithoutOwnerStep(since: string): RoutineFlowRun[];
  run(runId: string): RoutineFlowRun | null;
}

export function routineFlowStore(database: OpenBotDatabase): RoutineFlowStore {
  const store = databaseMethods<RoutineFlowStore>("routines", database, "flows");
  const createLink: RoutineFlowStore["createLink"] = (ownerAgentId, input, now) => ({
    ...store.createLink(ownerAgentId, input, now),
    fromAgentId: input.fromAgentId,
    toAgentId: input.toAgentId,
    instruction: input.instruction?.trim() ?? "",
  });
  return Object.create(store, { createLink: { value: createLink } });
}
