// biome-ignore-all format assist/source/organizeImports: compact token layout
import type{ UiBlockPromptOutcome, VaultRequestArguments }from"./prompts-types";import { INPUT_LIMITS } from "@openbot/contracts/input-limits";import type * as n0 from "@openbot/contracts/ipc";import{MCP_ELICITATION_DECISION_QUESTION_ID}from"@openbot/contracts/ipc";import type {DynamicRecord}from"@openbot/contracts/runtime-values";import{decodeSharedLocationAnswer}from"@openbot/contracts/team-protocol/ui-block-location-v1";import*as n1 from"@openbot/contracts/ui-blocks";import{sourceText}from"@openbot/i18n/source";import type{SavedApiKey}from"../agent-api-keys";import { nativeInlineAdapter, nativeDocument as nd, requireNative as rn } from "../native-request";import type{DynamicToolResult as D}from"../protocol";import{bridgeValue as bv}from"../rust-backend";type Q=n0.AgentPromptQuestion;type R=Record<$s,$s[]>;type A=n0.AgentPromptResolution;type B=n0.RespondToBrowserTakeoverInput["decision"];type U=n1.UiBlockSpec;type V=n1.UiBlockResponse;type K=n0.AgentApprovalPermissions;type MR={action:"accept"|"cancel"|"decline";content:DynamicRecord|$z;_meta:DynamicRecord|$z};const c=<X,>(a:$s,b:DynamicRecord={}):X=>rn(nd<X>("json",JSON.stringify(bv({op:`agentPromptLogic.${a}`,...b}))));const f0=<X,>(a:$s )=>(b:unknown):X=>c<X>(a,{a:b});const f1=<X,>(a:$s )=>(b:unknown,d:unknown):X=>c<X>(a,{a:b,b:d});const i = "Allow once";
const callNative = nativeInlineAdapter("agent/prompts", "openbot_native_prompts_v1");
const prompt = <T,>(op: $s, request: object) => rn(callNative<T>({ op, ...request }));
const consentLabels = { allowOnceLabel: i, allowAlwaysLabel: "Always allow" };
const DECLINED_KEYS = {
  appReconnect: "error.backend.mcpAppReconnect",
  signInPage: "error.backend.mcpServerSignInPage",
  requestDeclined: "error.backend.mcpServerRequestDeclined",
} as const;
const secretElicitationField=(a:$s,b:DynamicRecord|$u  )=>c<$b>("x42",{a,b:b??null});export{secretElicitationField};export const commandText=f0<$s|$z>("x44");export const promptQuestions=f0<Q[]>("x45");export const elicitationConsentQuestion=f1<Q|$z>("x46");export const elicitationFieldQuestions=(params: unknown, subject: $s) =>
  prompt<{ questions: Q[] }>("elicitationFieldQuestionsAll", {
    params,
    subject,
    limits: INPUT_LIMITS,
    moreOptionsTemplate: sourceText("status.agent.elicitationMoreOptions", { options: "{options}" }),
  }).questions;export const mcpSignInPage=f0<{url:$s;address:$s;}|$z>("x48");export const mcpElicitationQuestions=(params: unknown) =>
  prompt<{ questions: Q[] | $z }>("mcpElicitationQuestionsAll", {
    params,
    limits: INPUT_LIMITS,
    decisionId: MCP_ELICITATION_DECISION_QUESTION_ID,
    ...consentLabels,
    consentDeclineLabel: "Don't allow",
    questionTextTemplate: sourceText("status.agent.mcpSignInPage", {
      name: "{name}",
      url: "{url}",
      address: "{address}",
    }),
    doneLabel: sourceText("status.provider.confirmContinue"),
    signInDeclineLabel: sourceText("status.agent.mcpSignInPageDecline"),
    doneDetail: sourceText("status.agent.mcpSignInPageDoneDetail"),
    declineDetail: sourceText("status.agent.mcpSignInPageDeclineDetail"),
    moreOptionsTemplate: sourceText("status.agent.elicitationMoreOptions", { options: "{options}" }),
    headerLimit: INPUT_LIMITS.promptHeader,
    promptQuestionLimit: INPUT_LIMITS.promptQuestion,
  }).questions;export const declinedMcpElicitationText=(params: unknown) => {
  const { kind, name } = prompt<{ kind: "declined" | keyof typeof DECLINED_KEYS; name: $s }>(
    "declinedMcpElicitationTextAll",
    { params },
  );
  return kind === "declined"
    ? sourceText("error.backend.mcpRequestDeclined")
    : sourceText(DECLINED_KEYS[kind], { name });
};export const codexAppNeedsAutoReview=f0<$b>("x52");export const MCP_TOOL_CONSENT_ALLOW_ONCE: R={[MCP_ELICITATION_DECISION_QUESTION_ID]:[i]};export const mcpToolCallConsent=f0<$b>("x53");export const mcpElicitationResult=(params: unknown, answers: R) =>
  prompt<MR>("mcpElicitationResultAll", {
    params,
    answers,
    doneLabel: sourceText("status.provider.confirmContinue"),
    declineLabel: sourceText("status.agent.mcpSignInPageDecline"),
    ...consentLabels,
    declineConsentLabel: "Don't allow",
    optionLabelLimit: INPUT_LIMITS.promptOptionLabel,
  });export const promptQuestionsProblem=f0<$s|$z>("x55");export const validPromptQuestions=(a:Q[]  )=>promptQuestionsProblem(a)===null;export const questionPromptText=f1<$s>("x56");export const promptResolution=f1<A>("x57");export const dynamicPromptResult=f1<D>("x58");type DP=D|{answers:Record<$s,never>;note:$s;};export const detachedPromptResult=f0<DP>("x59");export const lateAnswerText=f1<$s>("x60");export const editedPreviewQuestions=(questions:Q[],spec:U|$u,preview:$s|$u):Q[]=>spec?.type==="confirm"&&preview!==undefined?c<Q[]>("x61",{a:questions,b:spec,c:preview}):questions;export const vaultLateAnswerText=f1<$s>("x62");export const quoted=f0<$s>("x63");type EP=D|{answers:Record<$s,never>;}|{action:"cancel";content:null;_meta:null;};export const expiredPromptResult=f0<EP>("x64");export function userMessagePromptResult(a:"dynamic-tool"|"user-input"|"ui-block",b:$s|$u,d=false):D|{answers:Record<$s,never>;note?:$s;}{return c<D|{answers:Record<$s,never>;note?:$s;}>("x65",{a,b:b??null,c:d});}export function uiBlockPromptResult(a:UiBlockPromptOutcome):D{return c<D>("x66",{a});}const API_KEY_FIELD_ID="key";export{API_KEY_FIELD_ID};const API_KEY_SCOPE_FIELD_ID=n1.UI_API_KEY_SCOPE_FIELD_ID;export{API_KEY_SCOPE_FIELD_ID};export const API_KEY_SCOPE_AGENT=sourceText("status.agent.apiKeyScope.agent");export const apiKeyFormSpec=(a: {
  name: $s;
  title: $s;
  placeholder?: $s | $u;
  submit?: $s | $u;
  vault?: $b | $u;
}) =>
  prompt<{ spec: U }>("apiKeyFormSpecAll", {
    ...a,
    allAgentsLabel: sourceText("status.agent.apiKeyScope.vault"),
    scopeLabel: sourceText("status.agent.apiKeyScope.label"),
    agentScopeLabel: sourceText("status.agent.apiKeyScope.agent"),
    apiKeyFieldId: API_KEY_FIELD_ID,
    apiKeyScopeFieldId: API_KEY_SCOPE_FIELD_ID,
  }).spec;export const apiKeyPromptResult=(a:$s,b:SavedApiKey|$z):D=>c<D>("x68",{a,b});export const locationFormSpec=(reason: $s) =>
  prompt<{ spec: U }>("locationFormSpecAll", {
    reason,
    fieldLabel: sourceText("status.agent.location.field"),
    placeholder: sourceText("status.agent.location.placeholder"),
    submitLabel: sourceText("status.agent.location.submit"),
    locationFieldId: n1.UI_LOCATION_FIELD_ID,
  }).spec;export function locationPromptResult(a:$s,b:V|$z):D{const d=b?.values?.[n1.UI_LOCATION_FIELD_ID];const e=typeof d==="string"?d.trim():"";const f=e?decodeSharedLocationAnswer(e):null;return c<D>("x70",{a,b:e,c:f?JSON.stringify(f):null});}export const vaultRequestFormSpec=(args: VaultRequestArguments) => {
  const result = prompt<{ error: $s } | { spec: U }>("vaultRequestFormSpecAll", {
    args,
    fields: n1.UI_VAULT_REQUEST_FIELDS[args.kind].map((id) => ({
      id,
      label: sourceText(`status.agent.vaultField.${id}`),
    })),
    expiryHint: sourceText("status.agent.vaultExpiryHint"),
    submitLabel: sourceText("status.agent.vaultSave"),
  });
  return "error" in result ? result.error : result.spec;
};export const vaultPromptResult=f1<D>("x72");export function browserTakeoverResult(a:B,b?:$s,d?:$s,e=false,f=false,g?:$s,h=false,j=false):D{return c<D>("x73",{a,b:b??null,c:d??null,d:e,e:f,f:g??null,g:h,h:j});}export const BROWSER_TAKEOVER_BLOCKS_TOOLS=c<$s>("x41");export const browserTakeoverWaitingResult=f1<D>("x74");export const ownerCardWaitingResult=f0<D>("x75");export const browserTakeoverReleasedResult=f1<D>("x76");export const browserTakeoverExpiredResult=():D=>c<D>("x77",{});export const browserUserControlResult=():D=>c<D>("x78",{});export function browserTakeoverError(a?:$s):D{return c<D>("x79",{a:a??null});}export const approvalPermissions=f0<K>("x80");export const browserTakeoverLateNotes=(a:$s|$u,b:$s|$u,d:$b,e:$s|$u,f:$b,g=false  )=>c<$s>("x81",{a:a??null,b:b??null,c:d,d:e??null,e:f,f:g}); type $s=string;type $b=boolean;type $u=undefined;type $z=null;
