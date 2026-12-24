import { replyAs, nativeResult } from "../src/backend/messaging/translation-replies";
import { nativeTranslation } from "../src/backend/native-translation";
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { DiscordHistoryMessage } from "@openbot/contracts/signal-protocol/discord-api";
import type { Effect } from "effect";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { bridgeValue } from "../src/backend/rust-backend";

const { callNativeOnly } = nativeTranslation("discord", "Discord translation", "runs the translation", "Discord");
interface DiscordRecentState {
  limit: number;
  nowMs: number;
  windowIndex: number;
  cursor: string;
  callsUsed: number;
  readCount: number;
  complete: boolean;
  leftOut: number;
  none: boolean;
}
const discordCdnResponseNative = (request: object) =>
  callNativeOnly("cdnResponse", request, replyAs<DynamicRecord>);
const discordCdnUrlAllowedNative = (request: object) =>
  callNativeOnly("cdnUrlAllowed", request, (value) => replyAs<{ allowed: boolean }>(value).allowed);
const discordEntriesNative = (messages: readonly DiscordHistoryMessage[], names: ReadonlyMap<string, string>) =>
  callNativeOnly("entries", { messages, names: [...names] }, (value) => replyAs<{ messages: object[] }>(value).messages);
const discordHistoryPageNative = (request: object) =>
  callNativeOnly("historyPage", request, replyAs<{ done: boolean; cursor: string | null }>);
const discordHistorySelectNative = (request: object) =>
  callNativeOnly("historySelect", request, replyAs<{ indices: number[] }>);
const discordHistoryStartNative = (request: object) =>
  callNativeOnly("historyStart", request, replyAs<{ cursor: string }>);
const discordMessageMentionIdsNative = (messages: readonly DiscordHistoryMessage[]) =>
  callNativeOnly("messageMentionIds", { messages }, (value) => replyAs<{ ids: string[] }>(value).ids);
const discordPlacesResultNative = (payload: unknown) =>
  callNativeOnly("placesResult", { payload }, replyAs<DynamicRecord>);
const discordRateLimitStepNative = (request: object) =>
  callNativeOnly("rateLimitStep", request, nativeResult("messagingDiscordRateLimitStep"));
const discordRecentReadNative = (request: object) =>
  callNativeOnly("recentRead", request, replyAs<{ state: DiscordRecentState; done: boolean }>);
const discordRecentResultNative = (request: object) =>
  callNativeOnly("recentResult", request, replyAs<{ indices: number[]; note: string | null }>);
const discordRecentStartNative = (request: object) =>
  callNativeOnly("recentStart", request, replyAs<{ mode: "thread"; before: string } | { mode: "channel"; state: DiscordRecentState }>);
const discordRecentWindowNative = (request: object) =>
  callNativeOnly("recentWindow", request, replyAs<{ state: DiscordRecentState; useVisible: boolean; breakAfter: boolean }>);
const discordRefusedNative = (isApiError: boolean, code: string | null, possiblyPostedCodes?: readonly string[], httpPrefix?: string) =>
  callNativeOnly("refusedStep", { isApiError, code, possiblyPostedCodes, httpPrefix }, (value) => replyAs<{ refused: boolean }>(value).refused);
const discordUploadText = (threadId: string | null, markdown: string) =>
  bridgeValue({
    op: "messagingDriverLogic.discordPlan",
    kind: "uploadText",
    guildId: "G1",
    channelId: "C1",
    threadId,
    filename: "a.txt",
    markdown,
  });
const discordChunkLengths = (text: string) => {
  const chunks = bridgeValue({ op: "messagingDriverLogic.discordChunks", text });
  return Array.isArray(chunks) ? chunks.map((chunk) => String(chunk).length) : chunks;
};
const discordVisibleMessagesNative = (request: object) =>
  callNativeOnly("visibleMessages", request, replyAs<{ indices: number[] }>);

const OUT = resolve(import.meta.dirname, "../.openbot-build/discord-driver-native-logic-e2e");
const REPORT = join(OUT, "report.json");

function message(id: string, content: string, extra: Partial<DiscordHistoryMessage> = {}): DiscordHistoryMessage {
  return {
    id,
    authorId: "2001",
    authorName: "Ann",
    authorIsBot: false,
    content,
    replyToId: null,
    sentAt: "2026-01-01T00:00:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
    ...extra,
  };
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  
  const cases: string[] = [];
  const check = async <T>(label: string, actual: Promise<T> | Effect.Effect<T>, expected: T) => {
    const value = actual instanceof Promise ? await actual : await runCauseEffect(actual);
    assert.deepEqual(value, expected, `${label} differs`);
    cases.push(label);
  };

  const epochMs = 1_420_070_400_000n;
  const before = "9999";
  await check(
    "upload-text-skip-whitespace",
    Promise.resolve(discordUploadText(null, "   ")),
    null,
  );
  await check(
    "upload-text-skip-many-chunks",
    Promise.resolve(discordUploadText(null, "x".repeat(2_000))),
    null,
  );
  await check(
    "upload-text-ok",
    Promise.resolve(discordUploadText("T1", "hello")),
    {
      op: "upload",
      guildId: "G1",
      channelId: "C1",
      replyTo: "T1",
      filename: "a.txt",
      content: "hello",
    },
  );
  await check(
    "chunks-default-limit",
    Promise.resolve(discordChunkLengths("x".repeat(2_000))),
    [1_952, 48],
  );
  await check(
    "history-start-chain",
    runCauseEffect(discordHistoryStartNative({ kind: "chain", threadKey: "1000", before })),
    { cursor: "999" },
  );
  await check(
    "history-start-preceding",
    runCauseEffect(discordHistoryStartNative({ kind: "preceding", before: (1_000_000n << 22n).toString() })),
    { cursor: ((100_000n << 22n) - 1n).toString() },
  );
  await check(
    "history-page-short",
    runCauseEffect(discordHistoryPageNative({ batchLength: 4, lastId: "3004", before, pagesUsed: 1 })),
    { done: true, cursor: "3004" },
  );
  await check(
    "history-page-full",
    runCauseEffect(discordHistoryPageNative({ batchLength: 100, lastId: "3004", before, pagesUsed: 1 })),
    { done: false, cursor: "3004" },
  );
  await check(
    "history-page-before",
    runCauseEffect(discordHistoryPageNative({ batchLength: 100, lastId: before, before, pagesUsed: 1 })),
    { done: true, cursor: before },
  );
  await check(
    "history-page-limit",
    runCauseEffect(discordHistoryPageNative({ batchLength: 100, lastId: "3004", before, pagesUsed: 3 })),
    { done: true, cursor: "3004" },
  );

  const chainMessages = [
    message("1000", "root"),
    message("1001", "bot answer", { authorIsBot: true, replyToId: "1000" }),
    message("1002", "follow", { replyToId: "1001" }),
    message("1003", "stray bot", { authorIsBot: true, replyToId: "1001" }),
    message("1004", "unrelated", { replyToId: "9999" }),
  ];
  await check(
    "history-select-chain",
    runCauseEffect(
      discordHistorySelectNative({
        kind: "chain",
        threadKey: "1000",
        before: "9999",
        pages: [chainMessages],
      }),
    ),
    { indices: [0, 1, 2] },
  );
  const precedingMessages = Array.from({ length: 12 }, (_, index) => message(String(100 + index), `m${index}`));
  await check(
    "history-select-preceding",
    runCauseEffect(
      discordHistorySelectNative({
        kind: "preceding",
        before: "1000",
        pages: [precedingMessages],
      }),
    ),
    { indices: [2, 3, 4, 5, 6, 7, 8, 9, 10, 11] },
  );

  const visibleMessages = [
    message("2000", "root"),
    message("2001", "   "),
    message("2002", "   ", {
      attachments: [
        {
          id: "7001",
          filename: "a.txt",
          contentType: "text/plain",
          size: 3,
          url: "https://cdn.discordapp.com/a.txt",
        },
      ],
    }),
    message("2003", "bot", { authorIsBot: true }),
    message("2004", "", { forwarded: true }),
    message("2005", "embed", { embeds: ["embed text"] }),
  ];
  await check(
    "visible-messages",
    runCauseEffect(discordVisibleMessagesNative({ messages: visibleMessages, excludeBots: true, afterId: "2000" })),
    { indices: [2, 4, 5] },
  );
  await check(
    "visible-messages-all",
    runCauseEffect(discordVisibleMessagesNative({ messages: visibleMessages, excludeBots: false, afterId: null })),
    { indices: [0, 2, 3, 4, 5] },
  );

  const namedMessages = [
    message("3000", "hi <@2001>", {
      attachments: [
        {
          id: "7001",
          filename: "a.txt",
          contentType: "text/plain",
          size: 3,
          url: "https://cdn.discordapp.com/a.txt",
        },
      ],
    }),
    message("3001", "bot text", { authorIsBot: true }),
  ];
  await check("message-mention-ids", runCauseEffect(discordMessageMentionIdsNative(namedMessages)), ["2001"]);
  await check("entries", runCauseEffect(discordEntriesNative(namedMessages, new Map([["2001", "Ann"]]))), [
    {
      id: "3000",
      authorName: "Ann",
      text: "hi @Ann\n(Attached files: a.txt)",
      sentAt: "2026-01-01T00:00:00.000Z",
      files: [
        {
          id: "7001",
          name: "a.txt",
          mimeType: "text/plain",
          size: 3,
          url: "https://cdn.discordapp.com/a.txt",
        },
      ],
    },
    {
      id: "3001",
      authorName: "Ann (bot)",
      text: "bot text",
      sentAt: "2026-01-01T00:00:00.000Z",
    },
  ]);

  await check("refused-default-codes", runCauseEffect(discordRefusedNative(true, "channel_not_found")), true);
  await check("refused-default-posted", runCauseEffect(discordRefusedNative(true, "discord_failed")), false);
  await check(
    "rate-limit-default-retry",
    runCauseEffect(
      discordRateLimitStepNative({ isApiError: true, code: "rate_limited", retryAfterMs: 10, attempt: 0 }),
    ),
    { action: "retry", waitMs: 10, notice: false },
  );
  await check(
    "rate-limit-default-limit",
    runCauseEffect(
      discordRateLimitStepNative({ isApiError: true, code: "rate_limited", retryAfterMs: 61_000, attempt: 0 }),
    ),
    { action: "fail", waitMs: 0, notice: false },
  );

  await check(
    "places-result",
    runCauseEffect(
      discordPlacesResultNative({
        channels: [
          { id: "3001", name: "general", kind: "channel" },
          { id: "3002", name: "thread x", kind: "thread" },
        ],
        omitted: 2,
      }),
    ),
    {
      places: [
        { id: "3001", name: "#general", kind: "channel" },
        { id: "3002", name: "thread x", kind: "thread" },
      ],
      note: "This server has 2 more places that this list leaves out: the oldest threads first. messaging_post also takes the id of a place that is not listed, such as the last number of its Discord link. messaging_history reads only listed places.",
    },
  );
  await check(
    "places-result-clean",
    runCauseEffect(discordPlacesResultNative({ channels: [{ id: "3001", name: "general", kind: "channel" }] })),
    { places: [{ id: "3001", name: "#general", kind: "channel" }] },
  );

  const nowMs = Number(epochMs + 10_000_000_000n);
  const start = await runCauseEffect(discordRecentStartNative({ nowMs, limit: 2, threadKey: null }));
  assert.equal(start.mode, "channel");
  assert.ok(start.mode === "channel");
  let recentState: DiscordRecentState = start.state;
  await check(
    "recent-start-cursor",
    Promise.resolve(recentState.cursor),
    (((BigInt(nowMs) - 3_600_000n - epochMs) << 22n) - 1n).toString(),
  );
  await check(
    "recent-thread-start",
    runCauseEffect(discordRecentStartNative({ nowMs: Number(epochMs + 1_000_000n), limit: 5, threadKey: "1000" })),
    { mode: "thread", before: (1_060_000n << 22n).toString() },
  );

  recentState = (await runCauseEffect(discordRecentReadNative({ state: recentState, batchLength: 0, lastId: null })))
    .state;
  let windowResult = await runCauseEffect(
    discordRecentWindowNative({ state: recentState, hasVisible: false, visibleCount: 0 }),
  );
  assert.equal(windowResult.useVisible, true);
  assert.equal(windowResult.breakAfter, false);
  assert.equal(windowResult.state.windowIndex, 1);
  assert.equal(windowResult.state.none, false);
  recentState = windowResult.state;
  await check(
    "recent-window-next-cursor",
    Promise.resolve(recentState.cursor),
    (((BigInt(nowMs) - 86_400_000n - epochMs) << 22n) - 1n).toString(),
  );
  recentState = (await runCauseEffect(discordRecentReadNative({ state: recentState, batchLength: 0, lastId: null })))
    .state;
  windowResult = await runCauseEffect(
    discordRecentWindowNative({ state: recentState, hasVisible: false, visibleCount: 0 }),
  );
  assert.equal(windowResult.state.windowIndex, 2);
  recentState = windowResult.state;
  recentState = (await runCauseEffect(discordRecentReadNative({ state: recentState, batchLength: 0, lastId: null })))
    .state;
  windowResult = await runCauseEffect(
    discordRecentWindowNative({ state: recentState, hasVisible: false, visibleCount: 0 }),
  );
  assert.equal(windowResult.breakAfter, true);
  assert.equal(windowResult.state.none, true);
  recentState = windowResult.state;
  await check("recent-result-none", runCauseEffect(discordRecentResultNative({ state: recentState, messages: [] })), {
    indices: [],
    note: "This Discord channel has no messages from the last 7 days. OpenBot reads only the last 7 days of a Discord channel.",
  });

  let readState = recentState;
  readState = { ...readState, complete: false, readCount: 0, none: false, callsUsed: 1, limit: 8, windowIndex: 2 };
  const readStep = await runCauseEffect(discordRecentReadNative({ state: readState, batchLength: 5, lastId: "4000" }));
  assert.equal(readStep.done, true);
  assert.equal(readStep.state.complete, true);
  readState = readStep.state;
  readState = { ...readState, complete: true, readCount: 5 };
  const leftWindow = await runCauseEffect(
    discordRecentWindowNative({ state: readState, hasVisible: true, visibleCount: 4 }),
  );
  assert.equal(leftWindow.useVisible, true);
  assert.equal(leftWindow.state.leftOut, 1);
  assert.equal(leftWindow.breakAfter, true);
  const fourMessages = [message("9", "a"), message("2", "b"), message("10", "c"), message("5", "d")];
  await check(
    "recent-result-left-out",
    runCauseEffect(discordRecentResultNative({ state: leftWindow.state, messages: fourMessages })),
    {
      indices: [1, 3, 0, 2],
      note: "1 message of this channel has no text or files that OpenBot can read, so it is left out. Possible causes: Discord gives OpenBot the text of a message only when the message mentions OpenBot, or the message is a system message, such as a member join. A person can mention OpenBot in a message so that OpenBot can read it.",
    },
  );
  const limitedState: DiscordRecentState = { ...leftWindow.state, limit: 2, leftOut: 0, none: false };
  await check(
    "recent-result-limit",
    runCauseEffect(discordRecentResultNative({ state: limitedState, messages: fourMessages })),
    { indices: [0, 2], note: null },
  );

  await check(
    "cdn-url-default-allowed",
    runCauseEffect(discordCdnUrlAllowedNative({ url: "https://cdn.discordapp.com/a.txt" })),
    true,
  );
  await check(
    "cdn-url-default-denied",
    runCauseEffect(discordCdnUrlAllowedNative({ url: "https://evil.example/a.txt" })),
    false,
  );
  await check(
    "cdn-url-explicit-empty",
    runCauseEffect(discordCdnUrlAllowedNative({ url: "https://cdn.discordapp.com/a.txt", allowedOrigins: [] })),
    false,
  );
  await check(
    "cdn-url-explicit-local",
    runCauseEffect(
      discordCdnUrlAllowedNative({ url: "http://127.0.0.1:8080/a", allowedOrigins: ["http://127.0.0.1:8080"] }),
    ),
    true,
  );
  await check(
    "cdn-response-redirect",
    runCauseEffect(
      discordCdnResponseNative({
        url: "http://127.0.0.1:8080/redir",
        status: 302,
        hasBody: false,
        location: "/file-ok",
        contentLength: null,
        maxBytes: 100,
        redirects: 0,
      }),
    ),
    { action: "redirect", url: "http://127.0.0.1:8080/file-ok" },
  );
  await check(
    "cdn-response-redirect-limit",
    runCauseEffect(
      discordCdnResponseNative({
        url: "http://127.0.0.1:8080/redir",
        status: 302,
        hasBody: false,
        location: "/file-ok",
        contentLength: null,
        maxBytes: 100,
        redirects: 3,
      }),
    ),
    { action: "error", code: "redirect" },
  );
  await check(
    "cdn-response-missing-location",
    runCauseEffect(
      discordCdnResponseNative({
        url: "http://127.0.0.1:8080/redir",
        status: 302,
        hasBody: false,
        location: null,
        contentLength: null,
        maxBytes: 100,
        redirects: 0,
      }),
    ),
    { action: "error", code: "redirect" },
  );
  await check(
    "cdn-response-http-error",
    runCauseEffect(
      discordCdnResponseNative({
        url: "http://127.0.0.1:8080/missing",
        status: 404,
        hasBody: true,
        location: null,
        contentLength: 4,
        maxBytes: 100,
        redirects: 0,
      }),
    ),
    { action: "error", code: "http_404" },
  );
  await check(
    "cdn-response-too-large",
    runCauseEffect(
      discordCdnResponseNative({
        url: "http://127.0.0.1:8080/big",
        status: 200,
        hasBody: true,
        location: null,
        contentLength: 101,
        maxBytes: 100,
        redirects: 0,
      }),
    ),
    { action: "error", code: "too_large" },
  );
  await check(
    "cdn-response-ok",
    runCauseEffect(
      discordCdnResponseNative({
        url: "http://127.0.0.1:8080/file-ok",
        status: 200,
        hasBody: true,
        location: null,
        contentLength: 10,
        maxBytes: 100,
        redirects: 0,
      }),
    ),
    { action: "ok" },
  );

  const report = { ok: true, cases };
  await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report)}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
