// biome-ignore-all format assist/source/organizeImports: compact token layout
import type {AccountDeviceCodeLoginStartResult, AccountLoginCompletedResult, AccountLoginStartResult, AccountRateLimitResult, AccountRateLimitsReadResult, AccountReadResult, ModelListResponse, ThreadItem, ThreadRecord, ThreadResponse, TurnResponse, } from "./protocol-types";export type {AccountDeviceCodeLoginStartResult, AccountLoginCompletedResult, AccountLoginStartResult, AccountRateLimitGroupResult, AccountRateLimitResult, AccountRateLimitsReadResult, AccountRateLimitWindowResult, AccountReadResult, AppServerNotification, AppServerRequest, DynamicToolCallParams, DynamicToolResult, ModelListResponse, RequestId, ResponseDecoder, RpcError, ThreadItem, ThreadResponse, TurnResponse, } from "./protocol-types";import { AGENT_PROVIDERS, PROVIDER_USAGE_RESET_OUTCOMES, type ProviderUsageResetOutcome } from "@openbot/contracts/ipc";import {decodeRecord } from "@openbot/contracts/ipc-decoding";import {type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";import { nativeDocument, nativeInlineAdapter, requireNative } from "./native-request";const native = nativeInlineAdapter("protocol", "openbot_native_protocol_engine_v1");
export const PROVIDER_STOPPED_WAITING = "provider-stopped-waiting";export const CLAUDE_API_KEY_ACCOUNT_TYPE = "claude-api-key";export const CLAUDE_CLI_API_KEY_ACCOUNT_TYPE = "claude-cli-api-key";export const CODEX_MODEL_PROVIDER_ACCOUNT_TYPE = "codex-model-provider";export const isCodexLoginType =(type : string |undefined) : boolean => native.required.codexLoginTypeNative(type);export const bindingWindow = <T extends { usedPercent: number; resetsAt?: number | null | undefined }>(
  weekly: T,
  monthly: T,
): T => (native.read("text", { op: "bindingWindow", weekly, monthly }, "choice") === "weekly" ? weekly : monthly);
export const decodeModelListResponse =(value : unknown) : ModelListResponse => native.required.modelListNative(value);export const decodeRecordResponse =(value : unknown) : DynamicRecord => decodeRecord(value, "response");export const decodeAccountReadResult =(value : unknown) : AccountReadResult => native.required.accountReadNative(value);export const decodeCodexAccountReadResult =(value : unknown) : AccountReadResult => native.required.codexAccountReadNative(value);function httpsUrl(text: string): string {
  const url = URL.canParse(text) ? new URL(text) : undefined;
  return requireNative(url?.protocol === "https:" ? url.toString() : undefined);
}

export function decodeAccountLoginStartResult(value: unknown): AccountLoginStartResult {
  const { loginId, authUrl } = native.required.loginStartNative(value);
  return { type: "chatgpt", loginId, authUrl: httpsUrl(authUrl) };
}

export function decodeAccountDeviceCodeLoginStartResult(value: unknown): AccountDeviceCodeLoginStartResult {
  const { loginId, verificationUrl, userCode } = native.required.deviceCodeNative(value);
  return { type: "chatgptDeviceCode", loginId, verificationUrl: httpsUrl(verificationUrl), userCode };
}

export const decodeAccountLoginCompletedResult =(value : unknown) : AccountLoginCompletedResult => native.required.loginCompletedNative(value);export const decodeAccountRateLimitsReadResult =(value : unknown) : AccountRateLimitsReadResult => native.read("envelope", { op: "rateLimitsRead", value, providers: AGENT_PROVIDERS }, "");export const decodeRateLimitResetCreditConsumeResult =(value : unknown) : ProviderUsageResetOutcome => native.read("text", { op: "resetOutcome", value, outcomes: PROVIDER_USAGE_RESET_OUTCOMES }, "outcome");export const decodeAccountRateLimitsUpdated =(value : unknown) : AccountRateLimitResult => native.required.rateLimitsUpdatedNative(value);export const decodeThreadResponse = (value: unknown): ThreadResponse =>
  native.read("envelope", { op: "threadResponse", value: decodeRecord(value, "thread response") }, "");
export const decodeTurnResponse =(value : unknown) : TurnResponse => native.required.turnResponseNative(value);export const decodeThreadRecord =(value : unknown) : ThreadRecord => requireNative(nativeDocument<ThreadRecord>("json", native.required.decodeThreadRecordNative(value)));export const decodeThreadItem =(value : unknown) : ThreadItem => native.required.threadItemNative(value);export const reasoningText =(item : unknown) : string => native.required.reasoningTextNative(item);export const isRecord =(value : unknown) : value is DynamicRecord => isDynamicRecord(value);
export function getString(record: unknown, key: string): string | null {
  const value = isRecord(record) && Object.hasOwn(record, key) ? record[key] : undefined;
  return typeof value === "string" ? value : null;
}
export function getRecord(record: unknown, key: string): DynamicRecord | null {
  const value = isRecord(record) && Object.hasOwn(record, key) ? record[key] : undefined;
  return isRecord(value) ? value : null;
}
export const bridgedToolName =(item : ThreadItem) : string |null => native.read("nullableText", { op: "bridgedToolName", value: item }, "name");export const qualifiedToolName =(name : string) : string => native.required.qualifiedToolNameNative(name);export function getArray(record: unknown, key: string): unknown[] {
  const value = isRecord(record) && Object.hasOwn(record, key) ? record[key] : undefined;
  return Array.isArray(value) ? value : [];
}
