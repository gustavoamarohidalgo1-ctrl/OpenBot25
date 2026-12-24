// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{AgentDashboard}from"./dashboard-tools-types";export type{AgentDashboard}from"./dashboard-tools-types";import{INPUT_LIMITS}from"@openbot/contracts/input-limits";import*as n0 from"@openbot/contracts/ipc";import{Effect}from"effect";import{z}from"zod";import{DashboardChangeRefused}from"../dashboard-store";import type{AgentToolRules}from"../agent-tools-rust-contract";import{nativeAdapter}from"../native-request";import{rustLogic}from"../rust-logic";import{StoredStateFailure}from"../stored-state-effects";import{type OpenBotToolResponse,openBotToolFailure,openBotToolResult}from"./routine-tools";const rules=rustLogic<AgentToolRules>("agentToolRules");const m=["list","add","update","move","resize","remove"]as const;const n=z.string().min(1).max(INPUT_LIMITS.identifier);const o=(a:number)=>z.number().int().min(1).max(a);export const dashboardToolSchema=z.strictObject({action:z.enum(m),cardId:n.optional(),title:z.string().max(n0.DASHBOARD_LIMITS.title).optional(),chart:z.string().max(n0.DASHBOARD_LIMITS.chartSource).optional(),number:z.string().max(n0.DASHBOARD_LIMITS.statValue).optional(),caption:z.string().max(n0.DASHBOARD_LIMITS.statCaption).optional(),text:z.string().max(n0.DASHBOARD_LIMITS.text).optional(),cols:o(n0.DASHBOARD_LIMITS.columns).optional(),rows:o(n0.DASHBOARD_LIMITS.rows).optional(),before:n.nullable().optional(),request:z.string().max(n0.DASHBOARD_LIMITS.request).optional(),refresh:z.strictObject({command:z.string().min(1).max(n0.DASHBOARD_LIMITS.refreshCommand),everySeconds:z.number().int().min(n0.DASHBOARD_LIMITS.refreshMinSeconds).max(n0.DASHBOARD_LIMITS.refreshMaxSeconds)}).nullable().optional()});type DashboardToolArguments=z.infer<typeof dashboardToolSchema>;const p="OpenBot could not save the Dashboard.";type DashboardPlan =
  | { kind: "error"; message: string }
  | {
      kind: "change";
      change: Exclude<n0.DashboardChange, n0.DashboardRefreshChange>;
      body?: n0.DashboardCardBody;
    };

const native = nativeAdapter("agent/dashboard-tools");

function refusedResponse(
  { reason, message }: DashboardChangeRefused,
  body: n0.DashboardCardBody | undefined,
  { cols = 1, rows = 1 }: DashboardToolArguments,
): OpenBotToolResponse {
  const nearest = reason === "size" && body ? n0.dashboardNearestSize(body, cols, rows) : null;
  const { text } = native.required.refusalResponse({
    reason,
    message,
    hasBody: Boolean(body),
    nearestCols: nearest?.cols ?? null,
    nearestRows: nearest?.rows ?? null,
    refreshMin: n0.DASHBOARD_LIMITS.refreshMinSeconds,
    refreshMax: n0.DASHBOARD_LIMITS.refreshMaxSeconds,
  });
  return openBotToolFailure(text, nearest ? { ...nearest } : undefined);
}

function listedResponse({ cards }: n0.DashboardSnapshot, agentId: string, cardId: string | undefined) {
  const listed = native.required.listedCards(
    agentId,
    cardId !== undefined,
    cards.map((card) => ({ ...card, chartType: n0.dashboardChartType(card.body) })),
  );
  if (cardId === undefined) return openBotToolResult({ cards: listed, cardLimit: n0.DASHBOARD_LIMITS.cards });
  const card = listed.find((entry) => entry.cardId === cardId);
  return card
    ? openBotToolResult({ card })
    : openBotToolFailure("No Dashboard card has this cardId. List the cards first.");
}

export function runDashboardTool(c:AgentDashboard,d:string,e:DashboardToolArguments,f:()=>string):Effect.Effect<OpenBotToolResponse,StoredStateFailure>{if(e.action==="list")return Effect.succeed(listedResponse(c.getSnapshot(),d,e.cardId));const g = native.read<DashboardPlan>("envelope", {
    op: "changeFor",
    ...e,
    agentId: d,
    newCardId: e.action === "add" ? f() : undefined,
    chartSource: e.chart === undefined ? undefined : n0.dashboardChartSource(e.chart),
  });
  if (g.kind === "error") return Effect.succeed(openBotToolFailure(g.message));
  const { change: h } = g;
  if(h.type==="update"&&h.patch.refresh!==undefined){const b=c.getSnapshot().cards.find(a=>a.id===h.cardId)?.agentId;if(b!==undefined&&b!==d)return Effect.succeed(openBotToolFailure("Only the agent that made this card can change its refresh."));}const i=(b:n0.DashboardSnapshot)=>rules("dashboardChangeResult",{type:h.type,cardId:h.type==="add"?h.card.id:h.cardId,cards:b.cards.map(({id,cols,rows})=>({id,cols,rows}))});const j=g.body??(h.type==="resize"?c.getSnapshot().cards.find(a=>a.id===h.cardId)?.body:undefined);const k=e.refresh?h.type==="add"?h.card.id:e.cardId:undefined;const l=(b:ReturnType<typeof i>)=>k===undefined?Effect.succeed(openBotToolResult(b)):c.runRefresh(k).pipe(Effect.map(a=>openBotToolResult(a==="ok"?{...b,firstUpdate:"done"}:{...b,firstUpdateFailed:native.required.refreshFailureTextNative(a)})));return c.mutate(h).pipe(Effect.map(i),Effect.flatMap(l),Effect.catch(a=>a.cause instanceof DashboardChangeRefused?Effect.succeed(refusedResponse(a.cause,j,e)):Effect.fail(new StoredStateFailure({cause:new Error(p)}))));}
