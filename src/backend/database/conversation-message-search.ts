import type { DatabaseSync } from "node:sqlite";
import * as ipc from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../native-request";
import type { MessageSearchPlan } from "./conversation-message-search-types";
import { databaseRows } from "./database-rows";
import { COLLAPSE_WHITESPACE_FUNCTION } from "./text-functions";

export type { MessageSearchPlan, MessageSearchQuery } from "./conversation-message-search-types";

export const SEARCH_LIVE_FUNCTION = "openbot_search_live";
const CHECK_EVERY_ROWS = 256;
export const SIDE_THREAD_EXCLUSION = `AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)
             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)`;

const adapter = nativeAdapter("database/conversation-queries");
export const { request: conversationQuery, required: queryOperations } = adapter;
export function decodeSearchCursor(cursor: string): number {
  const offset = adapter.api.decodeSearchCursorNative(cursor);
  if (offset === undefined) throw new Error("The conversation search cursor is invalid.");
  return offset;
}
const queryValue = <T>(op: string, input: DynamicRecord) => conversationQuery<{ value: T }>(op, input).value;

export const emptySearchPage = (): ipc.ConversationSearchPage => ({ results: [], total: 0, nextCursor: null });
export const normalizeSearchQuery = (query: string) => queryValue<string>("normalizeSearchQuery", { query });
export const searchTermCanUseIndex = (normalized: string) =>
  queryValue<boolean>("searchTermCanUseIndex", { normalized });
const likePattern = (value: string) => `%${queryValue<string>("escapeLike", { value })}%`;

export function messageSearchQuery(plan: MessageSearchPlan, checkLive = false) {
  const longestTerm = queryOperations.longestSearchTermNative(plan.normalized);
  return queryOperations.messageSearchSqlNative({
    ...plan,
    pattern: likePattern(plan.normalized),
    longestTermPattern: likePattern(longestTerm),
    longestTerm,
    checkLive,
    collapseFunction: COLLAPSE_WHITESPACE_FUNCTION,
    liveFunction: SEARCH_LIVE_FUNCTION,
    checkEveryRows: CHECK_EVERY_ROWS,
    routineQuietType: ipc.ROUTINE_QUIET_ANSWER_ITEM_TYPE,
    agentWelcomeType: ipc.AGENT_WELCOME_ITEM_TYPE,
    channelResumeType: ipc.CHANNEL_RESUME_ITEM_TYPE,
    skillPrefix: ipc.SKILL_EVENT_ITEM_TYPE_PREFIX,
    routinePrefix: ipc.ROUTINE_EVENT_ITEM_TYPE_PREFIX,
    routineRunPrefix: ipc.ROUTINE_RUN_EVENT_ITEM_TYPE_PREFIX,
    hostedPrefix: ipc.HOSTED_SITE_EVENT_ITEM_TYPE_PREFIX,
    marketplacePrefix: ipc.MARKETPLACE_SUGGESTION_ITEM_TYPE_PREFIX,
    settingLinkPrefix: ipc.SETTING_LINK_ITEM_TYPE_PREFIX,
  });
}

export const messageSearchPage = (rows: readonly DynamicRecord[], offset: number) =>
  conversationQuery<ipc.ConversationSearchPage>("messageSearchPageRows", { rows, offset });

export function runMessageSearch(database: DatabaseSync, plan: MessageSearchPlan, checkLive?: boolean) {
  const query = messageSearchQuery(plan, checkLive);
  return messageSearchPage(databaseRows(database.prepare(query.sql).all(...query.parameters)), plan.offset);
}
