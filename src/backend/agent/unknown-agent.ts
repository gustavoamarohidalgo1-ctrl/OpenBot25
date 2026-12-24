import type { AgentSummary } from "@openbot/contracts/ipc";
import { isGeneratedAgentId, isUuidV4 } from "@openbot/contracts/validation";
import { sourceText } from "@openbot/i18n/source";
import { nativeInlineAdapter } from "../native-request";

const NEAR_ID_EDITS = 2;
const callNative = nativeInlineAdapter("agent/unknown-agent", "openbot_native_unknown_agent_v1");

export function unknownAgentMessage(id: string, candidates: readonly AgentSummary[]): string {
  const decision = callNative.api.unknownAgent(
    id,
    isUuidV4(id) ? `agent-${id}` : null,
    NEAR_ID_EDITS,
    candidates.map((agent) => ({ id: agent.id, name: agent.name, generated: isGeneratedAgentId(agent.id) })),
  );
  if (decision?.kind !== "near") return sourceText("error.backend.agentIdUnknown", { id });
  const { name, nearId } = decision;
  return sourceText("error.backend.agentIdNear", { id, name: JSON.stringify(name), nearId });
}
