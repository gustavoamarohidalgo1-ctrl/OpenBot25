import { SIDEBAR_FOLDER_LEVELS, workflowTriggerFields } from "@openbot/contracts/ipc";
import { OPENBOT_BROWSER_NAMESPACE } from "../browser-tools";
import { nativeLibrary, requireNative } from "../native-request";
import { ROUTINE_INSTRUCTION_RULE } from "../routine-tool-schema";
import type { ToolGuidanceOptions } from "./tool-guidance-types";

const callNative = nativeLibrary("agent/tool-guidance");
const triggers = ["schedule", "github", "discord", "telegram", "slack"] as const;
const triggerFields = triggers.map((trigger) => {
  const fields = workflowTriggerFields({ kind: "trigger", fields: { trigger } });
  return `${trigger} ${fields.map((field) => field.name).join(" ")}`;
});
const TRIGGER_FIELD_RULE = `A trigger with no answer gives fixed fields: ${triggerFields.join("; ")}.`;

export const toolGuidance = (
  namespace: string,
  tool: string,
  options: ToolGuidanceOptions = { passwordVault: true },
): string[] =>
  requireNative(
    callNative.decode("toolGuidanceNative", {
      op: "toolGuidance",
      namespace,
      tool,
      passwordVault: options.passwordVault === true,
      browserNamespace: OPENBOT_BROWSER_NAMESPACE,
      sidebarLevels: SIDEBAR_FOLDER_LEVELS,
      routineRule: ROUTINE_INSTRUCTION_RULE,
      triggerRule: TRIGGER_FIELD_RULE,
    }),
  );
