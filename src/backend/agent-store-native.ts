import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { wellFormed } from "./native-guards";
import { nativeAdapter } from "./native-request";

const { duplicateName, permissionRefusalCodeNative, rebasedFolderNative } = nativeAdapter("agent-store").required;
export { permissionRefusalCodeNative, rebasedFolderNative };

export function duplicateAgentName(sourceName: string, existingNames: readonly string[]): string | null {
  const names = existingNames.map(wellFormed);
  const result = duplicateName(wellFormed(sourceName), names, INPUT_LIMITS.agentName, INPUT_LIMITS.hostAgents);
  return result.kind === "failed" ? null : result.name;
}
