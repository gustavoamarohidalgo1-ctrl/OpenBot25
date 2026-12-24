import { AGENT_PROVIDERS } from "@openbot/contracts/agent-providers";
import * as n0 from "@openbot/contracts/ipc";
import { nativeInlineAdapter, requireNative } from "../native-request";
import type { ServerPlace, SettingLinkSummary } from "./setting-links-types";

export type { SettingLinkSummary } from "./setting-links-types";

const LEVEL_NAMES: Record<n0.AgentPermissionLevel, string> = {
  workspace: "Workspace only",
  ask: "Ask first",
  full: "Full access",
};
const PROVIDER_WORDS = [...AGENT_PROVIDERS.filter((id) => id !== "acp"), "anthropic", "openai", "chatgpt", "gemini"];
const ACCOUNT_WORDS = ["account", "subscription"];
const SERVER_WORDS = ["server", "computer", "machine", "device", "laptop", "macbook", "imac", "mac", "pc", "vps"];
const callNative = nativeInlineAdapter("agent/setting-links", "openbot_native_setting_links_v1");
const operations = callNative.required;

export const settingLinkSummary = (id: n0.SettingLinkId) =>
  requireNative(callNative<SettingLinkSummary>({ op: "settingLinkSummary", id, entries: "catalog" }));

export function agentAccessSummary(
  summary: SettingLinkSummary,
  levels: readonly n0.AgentPermissionLevel[],
): SettingLinkSummary {
  if (summary.id !== "agent.access" || levels.length === n0.AGENT_PERMISSION_LEVELS.length) return summary;
  const change = operations.agentAccessSummaryNative(levels.map((level) => LEVEL_NAMES[level]));
  return change.kind === "same" ? summary : { ...summary, about: change.about };
}

export const searchSettingLinks = (query: string, limit = 5) =>
  requireNative(
    callNative<{ summaries: SettingLinkSummary[] }>({ op: "searchSettingLinks", query, limit, entries: "catalog" }),
  ).summaries;

export const searchChatPlaces = (query: string, limit = 1): ServerPlace[] =>
  operations.searchChatPlacesNative(query, limit, "catalog");

export const searchServerPlaces = (query: string, limit = 2): ServerPlace[] =>
  operations.searchServerPlacesNative(query, limit, "catalog", SERVER_WORDS, PROVIDER_WORDS, ACCOUNT_WORDS);
