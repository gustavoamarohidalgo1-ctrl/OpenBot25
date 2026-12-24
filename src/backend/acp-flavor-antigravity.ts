import { closeSync, openSync, readdirSync, readFileSync, readSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { RequestError } from "@agentclientprotocol/sdk";
import { sourceText } from "@openbot/i18n/source";
import type { CauseCode } from "@openbot/telemetry";
import { type AcpFlavor, planText, type TextPlan } from "./acp-flavor";
import { nativeAdapter } from "./native-request";
import { acpPreset } from "./provider-catalog";

const VERIFICATION =
  /Verification required\. Please complete verification in your browser\b|Please verify your account in your browser to continue\b|Verify your account to continue\./u;
const ACCOUNT_VERIFICATION = new RegExp(
  `${/^\s*(?:\u26A0\uFE0F?\s*)?Verification Required\b/u.source}|${VERIFICATION.source}|\\bVALIDATION_REQUIRED\\b`,
  "u",
);
const SESSION_LOST = /^\s*Agent connection was lost and could not be re-established: /u;
const ANSWER_IS_FAILURE = new RegExp(
  [
    /^\s*Agent execution error: /u.source,
    SESSION_LOST.source,
    /(?:^|\n)[^\n]*:\s+(https:\/\/accounts\.google\.com\/(?:v\d+\/)?signin\/[^\s]*auth_success_gemini[^\s]*)\s*$/u.source,
    /^\n\u26A0 /u.source,
    `^\\s*(?:\\u26A0\\uFE0F?\\s*)?(?:${VERIFICATION.source})`,
  ].join("|"),
  "u",
);
export const GEMINI_DIR_FLAG = "--gemini-dir=";
const LOG_WINDOW_MS = 10 * 60_000;
const LOG_TAIL_BYTES = 256 * 1024;
const windows = process.platform === "win32";

const native = nativeAdapter("acp-flavor-antigravity");
const antigravity = native.required;
const { answer } = native;
const nullablePlan = (op: string, fields: object) => {
  const plan = answer<TextPlan | null>(op, fields);
  return plan && planText(plan);
};

export const geminiSavedKeyLimitFailure = (text: string, error?: unknown): string | null =>
  nullablePlan("savedKeyLimitPlan", {
    text,
    errorState: error === undefined ? "none" : error instanceof RequestError ? "requestError" : "other",
  });

export const antigravityGeminiHome = (env: Readonly<Record<string, string | undefined>>): string =>
  antigravity.geminiHomeNative(env.GEMINI_HOME ?? null, homedir(), windows);

function attempt<T>(read: () => T, otherwise: T): T {
  try {
    return read();
  } catch {
    return otherwise;
  }
}

const readJson = (path: string): unknown => attempt(() => JSON.parse(readFileSync(path, "utf8")), undefined);
const folderNames = (path: string): string[] => attempt(() => readdirSync(path), []);

function appDataFolder(argv: readonly string[], name: string): string | null {
  const home = antigravity.flagValueNative(argv, GEMINI_DIR_FLAG);
  const appData = antigravity.flagValueNative(argv, "--app-data-dir=");
  return home && appData ? join(home, appData, name) : null;
}

function ownMcpServerNames(cwd: string, argv: readonly string[]): string[] {
  const home = antigravity.flagValueNative(argv, GEMINI_DIR_FLAG);
  const folders = [...(home ? [join(home, "config")] : []), join(cwd, ".agents")];
  return answer("ownNames", { values: folders.map((folder) => readJson(join(folder, "mcp_config.json"))) });
}

function readTail(path: string, size: number): string {
  const length = Math.min(size, LOG_TAIL_BYTES);
  const bytes = Buffer.alloc(length);
  const file = openSync(path, "r");
  try {
    return bytes.subarray(0, readSync(file, bytes, 0, length, size - length)).toString("utf8");
  } finally {
    closeSync(file);
  }
}

function recentLogs(argv: readonly string[], since = Date.now() - LOG_WINDOW_MS): string[] {
  const folder = appDataFolder(argv, "log");
  if (!folder) return [];
  return folderNames(folder)
    .filter((name) => name.endsWith(".log"))
    .flatMap((name) => {
      const path = join(folder, name);
      const file = attempt(() => statSync(path), undefined);
      return file?.isFile() && file.mtimeMs >= since ? [{ path, size: file.size, mtimeMs: file.mtimeMs }] : [];
    })
    .sort((left, right) => right.mtimeMs - left.mtimeMs)
    .flatMap(({ path, size }) => attempt(() => [readTail(path, size)], []));
}

const lastPrompt = (argv: readonly string[], sessionId: string, since?: number) =>
  antigravity.lastPromptSegmentNative(recentLogs(argv, since), sessionId);

function toolsWithRefusedFields(log: string, folder: string): string[] {
  if (antigravity.refusedFieldLogNative(log).length === 0) return [];
  const entries = antigravity.sortFolderNamesNative(folderNames(folder)).flatMap((server) =>
    folderNames(join(folder, server)).flatMap((file) => {
      const schema = file.endsWith(".json") ? readJson(join(folder, server, file)) : undefined;
      return schema === undefined ? [] : [{ server, file, schema }];
    }),
  );
  return answer("refusedTools", { log, entries });
}

function refusedMcpTools(text: string, argv: readonly string[], sessionId: string): string[] {
  const named = antigravity.namedRefusedToolsNative(text);
  if (named.length > 0) return named;
  const folder = appDataFolder(argv, "mcp");
  if (!folder) return [];
  const refused = toolsWithRefusedFields(text, folder);
  if (refused.length > 0 || !antigravity.terminatedAnswerNative(text)) return refused;
  const log = lastPrompt(argv, sessionId);
  if (log === null) return [];
  const logged = antigravity.namedRefusedToolsNative(log);
  return logged.length > 0 ? logged : toolsWithRefusedFields(log, folder);
}

function accountLink(text: string, argv: readonly string[]): string | null {
  const link = antigravity.accountLinkNative(text);
  if (link !== null || !ACCOUNT_VERIFICATION.test(text)) return link;
  return antigravity.verificationLinkNative(text) ?? antigravity.logAccountLinkNative(recentLogs(argv));
}

export const ANTIGRAVITY_ACP_FLAVOR: AcpFlavor = {
  ...acpPreset("antigravity"),
  ownMcpServerNames,
  sessionFiles: (argv, sessionId) => antigravity.sessionFilesNative(argv, sessionId, windows),
  relayStdioMcpServers: "unconfined",
  approvedEditSweep: /^\s*Tool call was approved but never executed\.?\s*$/u,
  sessionNotFound: ({ code, message, data }, sessionId) =>
    antigravity.sessionNotFound(code, message, sessionId, data ?? null),
  turnFailure: (error, detail, _redact, log) => {
    const plan = native.request<TextPlan & { log: string | null }>("turnFailureMessage", {
      isRequestError: error instanceof RequestError,
      detail,
    });
    if (plan.log !== null) log(plan.log);
    return planText(plan);
  },
  failureCause: (error) => (error === "refusal" ? "usage_limit" : null),
  sdkHarness: {
    failedSession: (stderrLine) => antigravity.failedSessionNative(stderrLine) ?? undefined,
    answerIsFailure: ANSWER_IS_FAILURE,
    retryNotice: antigravity.retryNoticeNative,
    emptyOutputFailure:
      /\bmodel output must contain either output text or tool calls, these cannot both be empty\b|\bModel produced invalid output\b/iu,
    textToolCall: {
      starts: ["```tool_code", "call:default_api:", "print(default_api."],
      whole:
        /^\s*(?:```tool_code\s*)?(?:call:default_api:[\w-]+\s*\{[\s\S]*\}|print\(default_api\.[\w-]+\([\s\S]*\)\))\s*(?:```\s*)?$/u,
    },
    turnFailure: (text) => planText(native.request("answerFailureMessage", { answer: text })),
    fallbackCause: (text, reachedModel) =>
      answer<CauseCode | null>("turnFailureCause", { answer: text, reachedModel }),
    accountLink,
    accountVerification: ACCOUNT_VERIFICATION,
    quota: (text) => nullablePlan("quotaPlan", { text }),
    mcpLoadFailure: antigravity.mcpLoadFailureNative,
    refusedMcpTools,
    loggedFailure: (text, argv, sessionId) =>
      antigravity.terminatedAnswerNative(text)
        ? antigravity.lastMatchTrimNative(lastPrompt(argv, sessionId), "executor")
        : null,
    silentFailure: (argv, sessionId, since) =>
      antigravity.lastMatchTrimNative(lastPrompt(argv, sessionId, since), "silent"),
    sessionLost: SESSION_LOST,
  },
  resumesAnswerAfterThought: {
    report:
      /^\s*(?:⚠️?\s*)?(?:Error: )?The stream was interrupted\. Please continue the task you were working on\.\s*$/u,
  },
  selfWakeTools: /\b(?:start|invoke)_subagent\b|^(?:Run(?:ning)? )?schedule\??$/u,
  contextCompaction: "handoff",
  listedModelRefused: ({ code, message }) => answer<boolean>("modelRefused", { code, message }),
  noModelsAfterRetry: () => sourceText("error.provider.geminiNoModels"),
};
