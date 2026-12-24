import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { SIDEBAR_FOLDER_LEVELS, workflowTriggerFields } from "@openbot/contracts/ipc";
import { toolGuidance } from "../src/backend/agent/tool-guidance";
import { OPENBOT_BROWSER_NAMESPACE } from "../src/backend/browser-tools";
import { ROUTINE_INSTRUCTION_RULE } from "../src/backend/routine-tool-schema";

type ToolGuidanceParams = NativeRecord <"ToolGuidanceParams">;
const callNative = nativeAdapter("agent/tool-guidance");
function toolGuidanceNative(params: ToolGuidanceParams): string[] | undefined { if (typeof params.namespace !== "string" || typeof params.tool !== "string")
    return undefined; if (typeof params.passwordVault !== "boolean" || typeof params.browserNamespace !== "string")
    return undefined; if (!Number.isInteger(params.sidebarLevels))
    return undefined; if (typeof params.routineRule !== "string" || typeof params.triggerRule !== "string")
    return undefined; return callNative.decode("toolGuidanceNative", { op: "toolGuidance", ...params }); }

const outDir = join(import.meta.dir, "..", ".openbot-build", "tool-guidance-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
  detail?: string;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean, detail?: string): void {
  results.push(detail === undefined ? { name, pass, nativeUsed } : { name, pass, nativeUsed, detail });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function diffDetail(expected: unknown, actual: unknown): string {
  const left = JSON.stringify(expected);
  const right = JSON.stringify(actual);
  let index = 0;
  while (index < Math.min(left.length, right.length) && left[index] === right[index]) {
    index += 1;
  }
  const start = Math.max(0, index - 40);
  return `at ${index}: expected ${JSON.stringify(left.slice(start, index + 80))} actual ${JSON.stringify(right.slice(start, index + 80))}`;
}

const triggerRule = `A trigger with no answer gives fixed fields: ${(
  ["schedule", "github", "discord", "telegram", "slack"] as const
)
  .map(
    (trigger) =>
      `${trigger} ${workflowTriggerFields({ kind: "trigger", fields: { trigger } })
        .map((field) => field.name)
        .join(" ")}`,
  )
  .join("; ")}.`;

function nativeParams(namespace: string, tool: string, passwordVault: boolean) {
  return {
    namespace,
    tool,
    passwordVault,
    browserNamespace: OPENBOT_BROWSER_NAMESPACE,
    sidebarLevels: SIDEBAR_FOLDER_LEVELS,
    routineRule: ROUTINE_INSTRUCTION_RULE,
    triggerRule,
  };
}

const openbotTools = [
  "list_tables",
  "query_data",
  "execute_data",
  "delete_table",
  "list_sites",
  "publish_site",
  "replace_site",
  "delete_site",
  "create_agent",
  "update_profile",
  "update_agents",
  "set_browser_profile",
  "add_agent_folders",
  "delete_agent",
  "read_agent",
  "list_models",
  "list_local_skills",
  "read_local_skill",
  "install_local_skill",
  "set_skill_enabled",
  "uninstall_skill",
  "list_sections",
  "create_section",
  "assign_agent_section",
  "rename_section",
  "delete_section",
  "list_routines",
  "create_routine",
  "create_webhook_routine",
  "update_webhook_routine",
  "update_routine",
  "delete_routine",
  "test_routine",
  "list_routine_flows",
  "connect_routine_agents",
  "disconnect_routine_agents",
  "list_workflows",
  "read_workflow",
  "edit_workflow",
  "delete_workflow",
  "run_workflow",
  "read_workflow_runs",
  "crm_find",
  "crm_customer",
  "crm_payments",
  "crm_propose",
  "html_render",
  "html_preview",
  "list_media_models",
  "generate_image",
  "generate_video",
  "dashboard",
  "set_backdrop",
  "react_to_user_message",
  "pin_message",
  "list_mcp_servers",
  "save_mcp_server",
  "test_mcp_server",
  "set_mcp_server_enabled",
  "remove_mcp_server",
  "send_feedback",
  "show_setting",
  "suggest_marketplace_app",
  "messaging_remember",
  "messaging_forget_memory",
  "messaging_history",
  "messaging_list_places",
  "messaging_post",
  "start_task",
  "message_task",
  "close_task",
  "request_api_key",
  "list_api_keys",
  "save_api_key",
  "remove_api_key",
  "interrupt_agent",
  "list_agents",
  "send_message",
  "list_channels",
  "send_to_channel",
  "create_channel",
  "update_channel",
  "unknown_tool",
];

for (const tool of openbotTools) {
  const expected = toolGuidance("openbot", tool);
  const actual = toolGuidance("openbot", tool);
  const native = toolGuidanceNative(nativeParams("openbot", tool, true));
  const pass = same(actual, expected) && same(native, expected);
  record(`openbot:${tool}`, pass, native !== undefined, pass ? undefined : diffDetail(expected, native));
}

const browserTools = [
  "snapshot",
  "click",
  "submit_secret",
  "list_logins",
  "request_takeover",
  "fill_card",
  "list_vault_items",
  "save_vault_item",
  "request_vault_item",
  "delete_vault_item",
  "request_link_payment",
  "request_near_payment",
  "fill_fields",
  "whatever",
];

for (const tool of browserTools) {
  const expected = toolGuidance(OPENBOT_BROWSER_NAMESPACE, tool);
  const actual = toolGuidance(OPENBOT_BROWSER_NAMESPACE, tool);
  const native = toolGuidanceNative(nativeParams(OPENBOT_BROWSER_NAMESPACE, tool, true));
  const pass = same(actual, expected) && same(native, expected);
  record(`browser:${tool}`, pass, native !== undefined, pass ? undefined : diffDetail(expected, native));
}

const optionCases: Array<{
  name: string;
  namespace: string;
  tool: string;
  options: { passwordVault?: boolean };
  passwordVault: boolean;
}> = [
  {
    name: "vault-off-sign-in",
    namespace: OPENBOT_BROWSER_NAMESPACE,
    tool: "submit_secret",
    options: { passwordVault: false },
    passwordVault: false,
  },
  {
    name: "vault-off-core",
    namespace: OPENBOT_BROWSER_NAMESPACE,
    tool: "snapshot",
    options: { passwordVault: false },
    passwordVault: false,
  },
  {
    name: "vault-undefined-sign-in",
    namespace: OPENBOT_BROWSER_NAMESPACE,
    tool: "submit_secret",
    options: {},
    passwordVault: false,
  },
  {
    name: "other-namespace",
    namespace: "other",
    tool: "click",
    options: { passwordVault: true },
    passwordVault: true,
  },
  {
    name: "empty-namespace",
    namespace: "",
    tool: "click",
    options: { passwordVault: true },
    passwordVault: true,
  },
];

for (const entry of optionCases) {
  const expected = toolGuidance(entry.namespace, entry.tool, entry.options);
  const actual = toolGuidance(entry.namespace, entry.tool, entry.options);
  const native = toolGuidanceNative(nativeParams(entry.namespace, entry.tool, entry.passwordVault));
  const pass = same(actual, expected) && same(native, expected);
  record(`option:${entry.name}`, pass, native !== undefined, pass ? undefined : diffDetail(expected, native));
}


const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} tool guidance case(s) differ. See ${join(outDir, "report.json")}`);
}
