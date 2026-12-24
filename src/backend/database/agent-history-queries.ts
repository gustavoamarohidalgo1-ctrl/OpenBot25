// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{AgentHistoryPlan,AgentHistoryReadResult,AgentHistorySelection,AgentHistoryStep}from"./agent-history-queries-types";export type{ AgentHistoryReadResult, AgentHistorySelection, AgentHistoryStep }from"./agent-history-queries-types";import*as n0 from"@openbot/contracts/ipc";import type{DynamicRecord}from"@openbot/contracts/runtime-values";import { nativeAdapter } from "../native-request";import type{DatabaseCore}from"./database-core";import*as n1 from"./database-rows";import{ORDER_KEY_COLUMNS,ORDER_KEY_DESC,ORDERED_THREAD_MESSAGES,readQuery}from"./read-query";const { prepareHistoryPlan, historyRowsStep } = nativeAdapter("database/thread-replay").required;export class HistoryReferenceUnavailable extends Error{constructor(){super("History reference is unavailable. Read recent history again.");}}export function prepareAgentHistoryRead(b:string,c:string,d:AgentHistorySelection):AgentHistoryPlan{const e={orderedCte:ORDERED_THREAD_MESSAGES,orderKeyColumns:ORDER_KEY_COLUMNS,orderKeyDesc:ORDER_KEY_DESC,contextResetType:n0.CONTEXT_RESET_ITEM_TYPE,agentExchangeType:n0.AGENT_EXCHANGE_ITEM_TYPE,noAnswerNoticeType:n0.NO_ANSWER_NOTICE_ITEM_TYPE,turnFailureNoticeType:n0.TURN_FAILURE_NOTICE_ITEM_TYPE,agentWelcomeType:n0.AGENT_WELCOME_ITEM_TYPE,channelResumeType:n0.CHANNEL_RESUME_ITEM_TYPE};const { bindings, ...f } = prepareHistoryPlan(b, c, d, e); return { ...f, rows: a => historyRowsStep(bindings, c, d, a, e) };}export const decodeHistoryMessages = (rows: readonly DynamicRecord[]) =>
  rows.map((row) => ({
    message: n1.decodeConversationMessageJson(n1.requiredStringColumn(row, "message_json")),
    providerSessionId: n1.optionalStringColumn(row, "provider_session_id"),
    beforeReset: n1.requiredNumberColumn(row, "before_reset") === 1,
  }));
export function* agentHistoryReading(
  agentId: string,
  threadId: string,
  selection: AgentHistorySelection,
): Generator<readonly AgentHistoryStep[], AgentHistoryReadResult, readonly DynamicRecord[][]> {
  const plan = prepareAgentHistoryRead(agentId, threadId, selection);
  const [owner = [], boundary = [], ...anchors] = yield [plan.owner, plan.boundary, ...plan.anchors];
  if (!owner.length) throw new Error("History is unavailable in this conversation.");
  const messageId = (row: DynamicRecord | undefined) => (row ? n1.requiredStringColumn(row, "message_id") : null);
  const resetMessageId = messageId(boundary[0]);
  const anchorMessageId = messageId(anchors.flat()[0]);
  if ((selection.messageId ?? selection.before) && anchorMessageId === null) throw new HistoryReferenceUnavailable();
  const [rows = []] = yield [plan.rows(anchorMessageId)];
  return { resetMessageId, messages: decodeHistoryMessages(rows) };
}
export class AgentHistoryQueries{readonly#a:DatabaseCore;constructor(b:DatabaseCore){this.#a=b;}read(agentId: string, threadId: string, selection: AgentHistorySelection): AgentHistoryReadResult {
  const reading = agentHistoryReading(agentId, threadId, selection);
  let step = reading.next([]);
  while (!step.done)
    step = reading.next(
      step.value.map(({ sql, params }) => n1.databaseRows(this.#a.connection.prepare(sql).all(...params))),
    );
  return step.value;
}turnTrace(b:string,c:string):n0.ConversationTurnTrace|null{const d=readQuery(this.#a.connection,"agentHistoryQueries.turnTrace").row(b,c);const e=d?n1.optionalStringColumn(d,"trace"):null;if(!e)return null;const f=JSON.parse(e);return n0.isConversationTurnTrace(f)?f:null;}}
