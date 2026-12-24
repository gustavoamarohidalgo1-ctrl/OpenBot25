import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter, requireNative } from "./native-request";

const native = nativeInlineAdapter("browser-tool-input", "openbot_native_browser_tool_input_v1");
const SECRET_TOOLS = new Set([
  "submit_secret",
  "fill_card",
  "list_logins",
  "list_vault_items",
  "save_vault_item",
  "request_vault_item",
  "delete_vault_item",
  "request_link_payment",
  "request_near_payment",
]);

export const repairBrowserToolInput = (tool: string, value: unknown): { value: unknown } =>
  !isDynamicRecord(value) || SECRET_TOOLS.has(tool)
    ? { value }
    : { value: requireNative(native.select("record", { op: "repairToolInput", tool, value })) };

export const repairBrowserStep = (step: DynamicRecord) =>
  typeof step.action === "string" ? native.required.repairBrowserStepNative(step) : step;
