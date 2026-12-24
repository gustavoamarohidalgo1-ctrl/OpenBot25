import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import {
  bindingWindow,
  bridgedToolName,
  decodeAccountDeviceCodeLoginStartResult,
  decodeAccountLoginCompletedResult,
  decodeAccountLoginStartResult,
  decodeAccountRateLimitsReadResult,
  decodeAccountRateLimitsUpdated,
  decodeAccountReadResult,
  decodeCodexAccountReadResult,
  decodeModelListResponse,
  decodeRateLimitResetCreditConsumeResult,
  decodeThreadItem,
  decodeThreadResponse,
  decodeTurnResponse,
  getArray,
  getRecord,
  getString,
  isCodexLoginType,
  qualifiedToolName,
  reasoningText,
  type ThreadItem,
} from "../src/backend/protocol";

const OUT = resolve(import.meta.dirname, "../.openbot-build/protocol-native-e2e");

function libraryFile(): "openbot_protocol.dll" | "libopenbot_protocol.dylib" | "libopenbot_protocol.so" {
  if (process.platform === "win32") return "openbot_protocol.dll";
  if (process.platform === "darwin") return "libopenbot_protocol.dylib";
  return "libopenbot_protocol.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly value: unknown } | { readonly error: string };

function outcome(run: () => unknown): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

function item(overrides: Partial<ThreadItem> = {}): ThreadItem {
  return { type: "agentMessage", ...overrides };
}

const CASES: readonly DecodeCase[] = [
  {
    name: "model-list-full",
    run: () =>
      outcome(() =>
        decodeModelListResponse({
          nextCursor: "cursor-1",
          steersTurns: true,
          data: [
            {
              model: "gpt-5",
              displayName: "GPT-5",
              defaultReasoningEffort: "medium",
              hidden: false,
              upgrade: "gpt-6",
              steersTurns: true,
              reasoningEffortConfigurable: true,
              serviceTiers: [{ id: "fast", name: "Fast" }, { name: "no-id" }, "junk"],
              additionalSpeedTiers: ["fast", 3],
              supportedReasoningEfforts: [{ reasoningEffort: "low" }, {}, null],
            },
            "junk",
            { model: 42 },
          ],
        }),
      ),
  },
  {
    name: "model-list-garbage",
    run: () => outcome(() => decodeModelListResponse(42)),
  },
  {
    name: "model-list-empty-cursor",
    run: () => outcome(() => decodeModelListResponse({ nextCursor: "", data: [] })),
  },
  {
    name: "account-read-null",
    run: () => outcome(() => decodeAccountReadResult({ account: null })),
  },
  {
    name: "account-read-workspace-fallback",
    run: () =>
      outcome(() =>
        decodeAccountReadResult({
          account: { type: "chatgpt", email: null, organization: null, workspaceName: "Acme" },
          requiresOpenaiAuth: true,
        }),
      ),
  },
  {
    name: "account-read-missing-type-throws",
    run: () => outcome(() => decodeAccountReadResult({ account: { email: "a@b.c" } })),
  },
  {
    name: "account-read-bad-bool-throws",
    run: () => outcome(() => decodeAccountReadResult({ account: null, requiresOpenaiAuth: "yes" })),
  },
  {
    name: "codex-account-synthetic",
    run: () => outcome(() => decodeCodexAccountReadResult({ account: null, requiresOpenaiAuth: false })),
  },
  {
    name: "codex-account-null-true",
    run: () => outcome(() => decodeCodexAccountReadResult({ account: null, requiresOpenaiAuth: true })),
  },
  {
    name: "login-start-ok",
    run: () =>
      outcome(() =>
        decodeAccountLoginStartResult({
          type: "chatgpt",
          authUrl: "HTTPS://Example.COM:443/login?x=1",
          loginId: "login-1",
        }),
      ),
  },
  {
    name: "login-start-http-throws",
    run: () =>
      outcome(() =>
        decodeAccountLoginStartResult({
          type: "chatgpt",
          authUrl: "http://example.com/login",
          loginId: "login-1",
        }),
      ),
  },
  {
    name: "login-start-bad-url-throws",
    run: () =>
      outcome(() => decodeAccountLoginStartResult({ type: "chatgpt", authUrl: "not a url", loginId: "login-1" })),
  },
  {
    name: "login-start-wrong-type-throws",
    run: () =>
      outcome(() => decodeAccountLoginStartResult({ type: "apiKey", authUrl: "https://example.com", loginId: "x" })),
  },
  {
    name: "device-code-ok",
    run: () =>
      outcome(() =>
        decodeAccountDeviceCodeLoginStartResult({
          type: "chatgptDeviceCode",
          verificationUrl: "https://example.com/verify",
          loginId: "login-2",
          userCode: "ABCD",
        }),
      ),
  },
  {
    name: "login-completed-nulls",
    run: () => outcome(() => decodeAccountLoginCompletedResult({ loginId: null, success: false, error: "no" })),
  },
  {
    name: "login-completed-missing-success-throws",
    run: () => outcome(() => decodeAccountLoginCompletedResult({})),
  },
  {
    name: "rate-limits-full",
    run: () =>
      outcome(() =>
        decodeAccountRateLimitsReadResult({
          rateLimits: {
            limitId: "lim-1",
            limitName: null,
            primary: { usedPercent: 40, resetsAt: 1000 },
            secondary: null,
            credits: { hasCredits: true, unlimited: false },
          },
          tertiary: { usedPercent: 5 },
          rateLimitsByLimitId: {
            lim1: { limitId: "lim1", primary: { windowDurationMins: 300 } },
            lim2: null,
          },
          groups: [
            {
              name: "group-1",
              models: ["gpt-5"],
              primary: null,
              secondary: { usedPercent: 10 },
            },
          ],
          sharedQuotaWith: "claude",
          rateLimitResetCredits: { availableCount: 2 },
          signedInEmail: "user@example.com",
        }),
      ),
  },
  {
    name: "rate-limits-credits-malformed",
    run: () =>
      outcome(() =>
        decodeAccountRateLimitsReadResult({
          rateLimits: { credits: { hasCredits: "yes" } },
          rateLimitResetCredits: { availableCount: -1 },
          tertiary: null,
          signedInEmail: "",
        }),
      ),
  },
  {
    name: "rate-limits-bad-provider-throws",
    run: () => outcome(() => decodeAccountRateLimitsReadResult({ sharedQuotaWith: "nope" })),
  },
  {
    name: "rate-limits-groups-bad-models-throws",
    run: () => outcome(() => decodeAccountRateLimitsReadResult({ groups: [{ name: "g", models: [1] }] })),
  },
  {
    name: "reset-outcome-ok",
    run: () => outcome(() => decodeRateLimitResetCreditConsumeResult({ outcome: "reset" })),
  },
  {
    name: "reset-outcome-bad-throws",
    run: () => outcome(() => decodeRateLimitResetCreditConsumeResult({ outcome: "boom" })),
  },
  {
    name: "rate-limits-updated-ok",
    run: () =>
      outcome(() => decodeAccountRateLimitsUpdated({ rateLimits: { limitId: "x", primary: { usedPercent: 1 } } })),
  },
  {
    name: "rate-limits-updated-null-throws",
    run: () => outcome(() => decodeAccountRateLimitsUpdated({ rateLimits: null })),
  },
  {
    name: "thread-response-nested",
    run: () =>
      outcome(() =>
        decodeThreadResponse({
          thread: {
            id: "thread-1",
            turns: [
              {
                id: "turn-1",
                status: "completed",
                items: [
                  { type: "userMessage", id: "i1", clientId: null, content: [{ type: "text", text: "hi" }] },
                  { type: "reasoning", summary: ["thinking"], content: ["ignored"] },
                ],
              },
            ],
          },
        }),
      ),
  },
  {
    name: "thread-response-not-record-throws",
    run: () => outcome(() => decodeThreadResponse(null)),
  },
  {
    name: "turn-response-status-null",
    run: () => outcome(() => decodeTurnResponse({ turn: { id: "turn-9", status: null } })),
  },
  {
    name: "turn-response-missing-id-throws",
    run: () => outcome(() => decodeTurnResponse({ turn: { status: "x" } })),
  },
  {
    name: "thread-item-full",
    run: () =>
      outcome(() =>
        decodeThreadItem({
          type: "mcpToolCall",
          id: "i2",
          name: "search",
          toolKind: "read",
          arguments: { q: "x" },
          result: { ok: true },
          phase: "commentary",
          content: [{ type: "text", text: "body" }, { type: "image" }],
        }),
      ),
  },
  {
    name: "thread-item-reasoning",
    run: () => outcome(() => decodeThreadItem({ type: "reasoning", id: "i3", content: ["a", 1, "b"] })),
  },
  {
    name: "thread-item-bad-content-throws",
    run: () => outcome(() => decodeThreadItem({ type: "userMessage", content: "nope" })),
  },
  {
    name: "thread-item-missing-type-throws",
    run: () => outcome(() => decodeThreadItem({ id: "i4" })),
  },
  {
    name: "reasoning-text-summary",
    run: () => outcome(() => reasoningText({ summary: ["s1", "s2"], content: ["c1"] })),
  },
  {
    name: "reasoning-text-content-fallback",
    run: () => outcome(() => reasoningText({ summary: [], content: ["c1", "c2"] })),
  },
  {
    name: "reasoning-text-non-record",
    run: () => outcome(() => reasoningText("junk")),
  },
  { name: "codex-login-chatgpt", run: () => outcome(() => isCodexLoginType("chatgpt")) },
  { name: "codex-login-model-provider", run: () => outcome(() => isCodexLoginType("codex-model-provider")) },
  { name: "codex-login-other", run: () => outcome(() => isCodexLoginType("other")) },
  { name: "codex-login-undefined", run: () => outcome(() => isCodexLoginType(undefined)) },
  {
    name: "get-string-hit",
    run: () => outcome(() => getString({ name: "value" }, "name")),
  },
  {
    name: "get-string-miss",
    run: () => outcome(() => getString({ name: 3 }, "name")),
  },
  {
    name: "get-record-hit",
    run: () => outcome(() => getRecord({ args: { a: 1 } }, "args")),
  },
  {
    name: "get-record-miss",
    run: () => outcome(() => getRecord({ args: [1] }, "args")),
  },
  {
    name: "get-array-hit",
    run: () => outcome(() => getArray({ list: [1, "x"] }, "list")),
  },
  {
    name: "get-array-miss",
    run: () => outcome(() => getArray(null, "list")),
  },
  { name: "qualified-mcp", run: () => outcome(() => qualifiedToolName("mcp__server__tool")) },
  { name: "qualified-plain", run: () => outcome(() => qualifiedToolName("server__tool")) },
  {
    name: "qualified-multi-underscore",
    run: () => outcome(() => qualifiedToolName("mcp__a__b__c")),
  },
  {
    name: "qualified-trim",
    run: () => outcome(() => qualifiedToolName("  server__tool  ")),
  },
  { name: "qualified-no-match", run: () => outcome(() => qualifiedToolName("plainname")) },
  { name: "qualified-empty", run: () => outcome(() => qualifiedToolName("   ")) },
  {
    name: "bridged-tool-name",
    run: () =>
      outcome(() => bridgedToolName(item({ tool: "tool_call", arguments: { name: "mcp__openbot__web_search" } }))),
  },
  {
    name: "bridged-name-fallback",
    run: () =>
      outcome(() => bridgedToolName(item({ name: "mcp__openbot__tool_call", arguments: { tool: "server__do" } }))),
  },
  {
    name: "bridged-not-bridged",
    run: () => outcome(() => bridgedToolName(item({ tool: "other", arguments: { name: "a__b" } }))),
  },
  {
    name: "bridged-no-arguments",
    run: () => outcome(() => bridgedToolName(item({ tool: "tool_call" }))),
  },
  {
    name: "binding-both-full-later-reset",
    run: () => outcome(() => bindingWindow({ usedPercent: 100, resetsAt: 100 }, { usedPercent: 100, resetsAt: 200 })),
  },
  {
    name: "binding-monthly-missing-reset",
    run: () => outcome(() => bindingWindow({ usedPercent: 100, resetsAt: 100 }, { usedPercent: 100 })),
  },
  {
    name: "binding-higher-monthly",
    run: () => outcome(() => bindingWindow({ usedPercent: 10 }, { usedPercent: 90 })),
  },
  {
    name: "binding-tie-weekly",
    run: () => outcome(() => bindingWindow({ usedPercent: 50 }, { usedPercent: 50 })),
  },
];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "model-list-full": {
    value: {
      nextCursor: "cursor-1",
      steersTurns: true,
      data: [
        {
          model: "gpt-5",
          displayName: "GPT-5",
          defaultReasoningEffort: "medium",
          upgrade: "gpt-6",
          hidden: false,
          steersTurns: true,
          reasoningEffortConfigurable: true,
          serviceTiers: [{ id: "fast", name: "Fast" }],
          additionalSpeedTiers: ["fast"],
          supportedReasoningEfforts: [{ reasoningEffort: "low" }],
        },
        {},
      ],
    },
  },
  "model-list-garbage": { value: { data: [] } },
  "model-list-empty-cursor": { value: { data: [] } },
  "account-read-null": { value: { account: null, requiresOpenaiAuth: false } },
  "account-read-workspace-fallback": {
    value: { account: { type: "chatgpt", email: null, organization: "Acme" }, requiresOpenaiAuth: true },
  },
  "account-read-missing-type-throws": { error: "Native operation is unavailable." },
  "account-read-bad-bool-throws": { error: "Native operation is unavailable." },
  "codex-account-synthetic": {
    value: { account: { type: "codex-model-provider", email: null }, requiresOpenaiAuth: false },
  },
  "codex-account-null-true": { value: { account: null, requiresOpenaiAuth: true } },
  "login-start-ok": { value: { type: "chatgpt", loginId: "login-1", authUrl: "https://example.com/login?x=1" } },
  "login-start-http-throws": { error: "Native operation is unavailable." },
  "login-start-bad-url-throws": { error: "Native operation is unavailable." },
  "login-start-wrong-type-throws": { error: "Native operation is unavailable." },
  "device-code-ok": {
    value: {
      type: "chatgptDeviceCode",
      loginId: "login-2",
      verificationUrl: "https://example.com/verify",
      userCode: "ABCD",
    },
  },
  "login-completed-nulls": { value: { loginId: null, success: false, error: "no" } },
  "login-completed-missing-success-throws": { error: "Native operation is unavailable." },
  "rate-limits-full": {
    value: {
      rateLimits: {
        limitId: "lim-1",
        limitName: null,
        primary: { usedPercent: 40, resetsAt: 1000 },
        secondary: null,
        credits: { available: true },
      },
      tertiary: { usedPercent: 5 },
      rateLimitsByLimitId: { lim1: { limitId: "lim1", primary: { windowDurationMins: 300 } } },
      groups: [{ name: "group-1", models: ["gpt-5"], primary: null, secondary: { usedPercent: 10 } }],
      sharedQuotaWith: "claude",
      rateLimitResetCredits: { availableCount: 2 },
      signedInEmail: "user@example.com",
    },
  },
  "rate-limits-credits-malformed": { value: { rateLimits: { credits: null }, rateLimitResetCredits: null } },
  "rate-limits-bad-provider-throws": { error: "Native operation is unavailable." },
  "rate-limits-groups-bad-models-throws": { error: "Native operation is unavailable." },
  "reset-outcome-ok": { value: "reset" },
  "reset-outcome-bad-throws": { error: "Native operation is unavailable." },
  "rate-limits-updated-ok": { value: { limitId: "x", primary: { usedPercent: 1 } } },
  "rate-limits-updated-null-throws": { error: "Native operation is unavailable." },
  "thread-response-nested": {
    value: {
      thread: {
        id: "thread-1",
        turns: [
          {
            id: "turn-1",
            status: "completed",
            items: [
              { type: "userMessage", id: "i1", clientId: null, content: [{ type: "text", text: "hi" }] },
              { type: "agentMessage", text: "thinking", phase: "commentary" },
            ],
          },
        ],
      },
    },
  },
  "thread-response-not-record-throws": { error: "Invalid thread response." },
  "turn-response-status-null": { value: { turn: { id: "turn-9" } } },
  "turn-response-missing-id-throws": { error: "Native operation is unavailable." },
  "thread-item-full": {
    value: {
      type: "mcpToolCall",
      id: "i2",
      name: "search",
      toolKind: "read",
      phase: "commentary",
      arguments: { q: "x" },
      result: { ok: true },
      content: [{ type: "text", text: "body" }, { type: "image" }],
    },
  },
  "thread-item-reasoning": { value: { type: "agentMessage", id: "i3", text: "a\n\nb", phase: "commentary" } },
  "thread-item-bad-content-throws": { error: "Native operation is unavailable." },
  "thread-item-missing-type-throws": { error: "Native operation is unavailable." },
  "reasoning-text-summary": { value: "s1\n\ns2" },
  "reasoning-text-content-fallback": { value: "c1\n\nc2" },
  "reasoning-text-non-record": { value: "" },
  "codex-login-chatgpt": { value: true },
  "codex-login-model-provider": { value: true },
  "codex-login-other": { value: false },
  "codex-login-undefined": { value: false },
  "get-string-hit": { value: "value" },
  "get-string-miss": { value: null },
  "get-record-hit": { value: { a: 1 } },
  "get-record-miss": { value: null },
  "get-array-hit": { value: [1, "x"] },
  "get-array-miss": { value: [] },
  "qualified-mcp": { value: "server.tool" },
  "qualified-plain": { value: "server.tool" },
  "qualified-multi-underscore": { value: "a.b__c" },
  "qualified-trim": { value: "server.tool" },
  "qualified-no-match": { value: "plainname" },
  "qualified-empty": { value: "" },
  "bridged-tool-name": { value: "openbot.web_search" },
  "bridged-name-fallback": { value: "server.do" },
  "bridged-not-bridged": { value: null },
  "bridged-no-arguments": { value: null },
  "binding-both-full-later-reset": { value: { usedPercent: 100, resetsAt: 200 } },
  "binding-monthly-missing-reset": { value: { usedPercent: 100 } },
  "binding-higher-monthly": { value: { usedPercent: 90 } },
  "binding-tie-weekly": { value: { usedPercent: 50 } },
};

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_PROTOCOL_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `protocol library not found at ${libraryPath}`);

  for (const { name, run } of CASES) {
    results.push({ name, pass: isDeepStrictEqual(JSON.parse(JSON.stringify(run())), EXPECTED[name]) });
  }

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
