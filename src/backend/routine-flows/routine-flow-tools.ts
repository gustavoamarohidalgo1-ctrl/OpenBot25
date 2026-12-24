import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { z } from "zod";
import { openBotToolFailure, openBotToolResult } from "../agent/routine-tools";
import { ToolOperationFailed, toolStep } from "../agent/tool-operation";
import { backendLogicCall, backendLogicRecord } from "../backend-logic";
import { RoutineFlowError } from "./routine-flow-store";
import type { RoutineFlowTools } from "./routine-flow-tools-types";

export type { RoutineFlowTools } from "./routine-flow-tools-types";

const identifier = z.string().min(1).max(INPUT_LIMITS.identifier);
const listSchema = z.object({ agentId: identifier.optional() }).strict();
const connectSchema = z
  .object({
    routineId: identifier,
    fromAgentId: identifier,
    toAgentId: identifier,
    instruction: z.string().max(INPUT_LIMITS.routineInstruction).optional(),
  })
  .strict();
const disconnectSchema = z.object({ linkId: identifier }).strict();

export const ROUTINE_FLOW_TOOL_DEFINITIONS = [
  {
    name: "list_routine_flows",
    description:
      "List the routines on an agent's routine canvas, yours when you omit agentId, and the links of each routine. A link hands one agent's answer in a routine run to the next agent.",
    shape: listSchema.shape,
  },
  {
    name: "connect_routine_agents",
    description:
      "Add a link to a routine flow: after fromAgentId answers in a run of routineId, its answer goes to toAgentId with the optional instruction. fromAgentId must be the routine's own agent or an agent the flow already reaches. The link applies to runs that start after it is made.",
    shape: connectSchema.shape,
  },
  {
    name: "disconnect_routine_agents",
    description:
      "Remove one link from a routine flow by its linkId from list_routine_flows. Links that only this link kept in the flow are removed too.",
    shape: disconnectSchema.shape,
  },
] as const;

const NAMES = new Set<string>(ROUTINE_FLOW_TOOL_DEFINITIONS.map((tool) => tool.name));

export const handleRoutineFlowTool = Effect.fn("RoutineFlowTools.handle")(function* (
  tool: string,
  args: unknown,
  senderAgentId: string,
  flows: RoutineFlowTools | null,
  agentIds: ReadonlySet<string>,
) {
  if (!NAMES.has(tool)) return null;
  if (!flows) return yield* new ToolOperationFailed({ cause: new Error("Routine flows are unavailable.") });
  const unknownError = (ids: readonly string[]) => {
    const raw = backendLogicCall("routineFlowUnknownAgent", { ids: [...ids], agentIds: [...agentIds] });
    return isDynamicRecord(raw) && isString(raw.error) ? raw.error : null;
  };
  const operation = Effect.gen(function* () {
    if (tool === "list_routine_flows") {
      const input = yield* toolStep(() => listSchema.parse(args ?? {}));
      const agentId = input.agentId ?? senderAgentId;
      const missing = unknownError([agentId]);
      if (missing) return openBotToolFailure(missing);
      const canvas = yield* flows.canvas(agentId);
      return openBotToolResult(backendLogicRecord("routineFlowCanvasPayload", { canvas }));
    }
    if (tool === "connect_routine_agents") {
      const input = yield* toolStep(() => connectSchema.parse(args));
      const missing = unknownError([input.fromAgentId, input.toAgentId]);
      if (missing) return openBotToolFailure(missing);
      const link = yield* flows.connect({
        routineId: input.routineId,
        fromAgentId: input.fromAgentId,
        toAgentId: input.toAgentId,
        ...(input.instruction === undefined ? {} : { instruction: input.instruction }),
      });
      return openBotToolResult({ linkId: link.id });
    }
    const input = yield* toolStep(() => disconnectSchema.parse(args));
    yield* flows.disconnect(input);
    return openBotToolResult({ removed: input.linkId });
  });
  return yield* operation.pipe(
    Effect.catchTag("RoutineFlowFailed", (failure) =>
      failure.cause instanceof RoutineFlowError
        ? Effect.succeed(openBotToolFailure(failure.cause.message))
        : Effect.fail(new ToolOperationFailed({ cause: failure.cause })),
    ),
  );
});
