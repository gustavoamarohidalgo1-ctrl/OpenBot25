import { backendLogicBool } from "./backend-logic";
import type { DynamicToolNamespace } from "./local-mcp-bridge";
import type { DynamicToolResult } from "./protocol";

export const isNamespace = (value: unknown): value is DynamicToolNamespace =>
  backendLogicBool("isNamespace", { value: value ?? null });

export const hasToolResultShape = (value: unknown): value is DynamicToolResult =>
  backendLogicBool("hasToolResultShape", { value: value ?? null });
