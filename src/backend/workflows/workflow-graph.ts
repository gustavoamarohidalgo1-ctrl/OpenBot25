import { WORKFLOW_RUNTIME_FIELDS, type WorkflowFieldValue, type WorkflowNode } from "@openbot/contracts/ipc";
import { operations } from "./workflow-walk-text-native";

export function nodeTimezone({ fields: { timezone } }: WorkflowNode): string | null {
  return operations.nodeTimezoneNative(typeof timezone === "string" ? timezone : null);
}

export function runtimeFields({ kind, fields }: WorkflowNode): Record<string, WorkflowFieldValue> {
  const names = operations.runtimeFieldNamesNative(
    WORKFLOW_RUNTIME_FIELDS[kind].map((name) => ({
      name,
      present: fields[name] !== undefined,
      emptyString: fields[name] === "",
    })),
  );
  return Object.fromEntries(names.map((name) => [name, fields[name] ?? ""]));
}
