import { replyAs } from "../src/backend/messaging/translation-replies";
import { nativeTranslation } from "../src/backend/native-translation";
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { runCauseEffect } from "../src/backend/effect-boundary";

const { callNativeOnly } = nativeTranslation("slack", "Slack translation", "runs the translation", "Slack");
const slackAssembleEntriesNative = (params: object) =>
  callNativeOnly("assembleEntries", params, (value) => replyAs<{ entries: DynamicRecord[] }>(value).entries);
const slackJoinPageNative = (page: DynamicRecord) =>
  callNativeOnly("joinPage", { page }, replyAs<{ channels: string[]; cursor: string | null }>);
const slackMessageContentNative = (params: object) =>
  callNativeOnly("messageContent", params, replyAs<{ text: string; blocks: unknown[] }>);
const slackPlaceFromInfoNative = (response: DynamicRecord | null) =>
  callNativeOnly("placeFromInfo", { response }, (value) => replyAs<{ place: DynamicRecord | null }>(value).place);
const slackPlacesPageNative = (params: object) =>
  callNativeOnly("placesPage", params, replyAs<{ places: DynamicRecord[]; cursor: string | null }>);
const slackSelectHistoryNative = (params: object) =>
  callNativeOnly("selectHistory", params, (value) => replyAs<{ messages: DynamicRecord[] }>(value).messages);
const slackSelectRecentNative = (params: object) =>
  callNativeOnly("selectRecent", params, (value) => replyAs<{ messages: DynamicRecord[] }>(value).messages);
const slackStatusTextNative = (text: string) =>
  callNativeOnly("statusText", { text }, (value) => replyAs<{ text: string }>(value).text);
const slackThreadPageNative = (response: DynamicRecord) =>
  callNativeOnly("threadPage", { response }, replyAs<{ messages: DynamicRecord[]; cursor: string | null }>);

const OUT = resolve(import.meta.dirname, "../.openbot-build/slack-driver-planning-e2e");
const REPORT = join(OUT, "report.json");

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const cases: string[] = [];
  const check = async (label: string, run: () => Promise<unknown>, expected: unknown) => {
    assert.deepEqual(await run(), expected, `${label} differs`);
    cases.push(label);
  };

  await check("status-text", async () => runCauseEffect(slackStatusTextNative("**bold** hi")), "*bold* hi");

  await check(
    "message-content-buttons",
    async () =>
      runCauseEffect(
        slackMessageContentNative({
          text: "**bold** hi",
          buttons: [
            { action: "accept", label: "OK", token: "tok1", style: "primary" },
            { action: "decline", label: "No", token: "tok2" },
          ],
          actionIds: { accept: "openbot_accept", decline: "openbot_decline", stop: "openbot_stop" },
        }),
      ),
    {
      text: "*bold* hi",
      blocks: [
        { type: "section", text: { type: "mrkdwn", text: "*bold* hi" } },
        {
          type: "actions",
          elements: [
            {
              type: "button",
              action_id: "openbot_accept",
              text: { type: "plain_text", text: "OK" },
              value: "tok1",
              style: "primary",
            },
            {
              type: "button",
              action_id: "openbot_decline",
              text: { type: "plain_text", text: "No" },
              value: "tok2",
            },
          ],
        },
      ],
    },
  );

  await check(
    "message-content-plain",
    async () => runCauseEffect(slackMessageContentNative({ text: "plain", buttons: [], actionIds: {} })),
    { text: "plain", blocks: [] },
  );

  const historyResponse = {
    messages: [
      { ts: "1.5", user: "U2", text: "a" },
      { ts: "1.6", user: "UBOT", text: "bot" },
      { ts: "1.7", user: "U3", bot_id: "B1", text: "bot two" },
      { ts: "1.8", user: "U4", text: "b" },
      { ts: "1.9", user: "U5", text: "c" },
      "bad",
    ],
  };
  await check(
    "select-history-range",
    async () =>
      runCauseEffect(
        slackSelectHistoryNative({
          response: historyResponse,
          botUserId: "UBOT",
          beforeId: "1.85",
          afterId: "1.5",
        }),
      ),
    [{ ts: "1.8", user: "U4", text: "b" }],
  );
  await check(
    "select-history-no-after",
    async () =>
      runCauseEffect(
        slackSelectHistoryNative({ response: historyResponse, botUserId: "UBOT", beforeId: "1.85", afterId: null }),
      ),
    [
      { ts: "1.5", user: "U2", text: "a" },
      { ts: "1.8", user: "U4", text: "b" },
    ],
  );

  const recentMessages = [
    { ts: "1.0", user: "U1", text: "a" },
    { ts: "1.1", user: "U1", text: "b", subtype: "file_share" },
    { ts: "1.2", user: "U1", text: "c", subtype: "channel_join" },
    { ts: "1.3", bot_id: "B1", text: "d" },
    { ts: "1.4", text: "no author" },
    { user: "U1", text: "no ts" },
    { ts: "1.5", user: "U1", text: "e" },
  ];
  await check("select-recent", async () => runCauseEffect(slackSelectRecentNative({ messages: recentMessages })), [
    { ts: "1.0", user: "U1", text: "a" },
    { ts: "1.1", user: "U1", text: "b", subtype: "file_share" },
    { ts: "1.3", bot_id: "B1", text: "d" },
    { ts: "1.5", user: "U1", text: "e" },
  ]);

  await check(
    "thread-page",
    async () =>
      runCauseEffect(
        slackThreadPageNative({
          messages: [{ ts: "1.0" }, { ts: "1.1" }, 7],
          response_metadata: { next_cursor: "next" },
        }),
      ),
    { messages: [{ ts: "1.0" }, { ts: "1.1" }], cursor: "next" },
  );
  await check(
    "thread-page-end",
    async () =>
      runCauseEffect(slackThreadPageNative({ messages: [{ ts: "1.0" }], response_metadata: { next_cursor: "" } })),
    { messages: [{ ts: "1.0" }], cursor: null },
  );

  await check(
    "assemble-entries",
    async () =>
      runCauseEffect(
        slackAssembleEntriesNative({
          messages: [{ ts: "2.5", reply_count: 3 }, { ts: "1.5" }, { ts: "3.5", reply_count: 0 }],
          namedTexts: ["second", "first", ""],
          attachedTexts: ["(Attached files: a.txt)", "", "(Attached files: b.txt)"],
          authors: ["Bot", "Alice", "Bob"],
          withReplyCounts: true,
        }),
      ),
    [
      {
        id: "1.5",
        authorName: "Alice",
        text: "first",
        sentAt: "1970-01-01T00:00:01.500Z",
      },
      {
        id: "2.5",
        authorName: "Bot",
        text: "second\n(Attached files: a.txt) (thread with 3 replies)",
        sentAt: "1970-01-01T00:00:02.500Z",
      },
      {
        id: "3.5",
        authorName: "Bob",
        text: "(Attached files: b.txt)",
        sentAt: "1970-01-01T00:00:03.500Z",
      },
    ],
  );

  await check(
    "assemble-entries-limit",
    async () =>
      runCauseEffect(
        slackAssembleEntriesNative({
          messages: [{ ts: "2.5" }, { ts: "1.5" }],
          namedTexts: ["b", "a"],
          attachedTexts: ["", ""],
          authors: ["B", "A"],
          withReplyCounts: false,
          limit: 1,
        }),
      ),
    [{ id: "2.5", authorName: "B", text: "b", sentAt: "1970-01-01T00:00:02.500Z" }],
  );

  await check(
    "places-page",
    async () =>
      runCauseEffect(
        slackPlacesPageNative({
          page: {
            channels: [
              { id: "C1", name: "one" },
              { id: "C2", name: "two", is_private: true },
              { id: "C3", name: 4 },
              "bad",
            ],
            response_metadata: { next_cursor: "page2" },
          },
          count: 0,
        }),
      ),
    {
      places: [
        { id: "C1", name: "#one", kind: "channel" },
        { id: "C2", name: "#two", kind: "private" },
      ],
      cursor: "page2",
    },
  );
  await check(
    "places-page-limit",
    async () =>
      runCauseEffect(
        slackPlacesPageNative({
          page: {
            channels: [
              { id: "C1", name: "one" },
              { id: "C2", name: "two" },
            ],
            response_metadata: { next_cursor: "page2" },
          },
          count: 499,
        }),
      ),
    { places: [{ id: "C1", name: "#one", kind: "channel" }], cursor: null },
  );

  await check(
    "place-from-info",
    async () =>
      runCauseEffect(
        slackPlaceFromInfoNative({
          channel: { id: "C1", name: "general", is_member: true, is_private: false },
        }),
      ),
    { id: "C1", name: "#general", kind: "channel" },
  );
  await check(
    "place-from-info-private",
    async () =>
      runCauseEffect(
        slackPlaceFromInfoNative({
          channel: { id: "C2", name: "secret", is_member: true, is_private: true },
        }),
      ),
    { id: "C2", name: "#secret", kind: "private" },
  );
  await check(
    "place-from-info-archived",
    async () =>
      runCauseEffect(
        slackPlaceFromInfoNative({
          channel: { id: "C1", name: "old", is_member: true, is_archived: true },
        }),
      ),
    null,
  );
  await check("place-from-info-missing", async () => runCauseEffect(slackPlaceFromInfoNative(null)), null);

  await check(
    "join-page",
    async () =>
      runCauseEffect(
        slackJoinPageNative({
          channels: [{ id: "C1", is_member: true }, { id: "C9" }, { id: "C8", is_member: false }, { name: "x" }],
          response_metadata: { next_cursor: "page2" },
        }),
      ),
    { channels: ["C9", "C8"], cursor: "page2" },
  );

  const report = { ok: true, cases };
  await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`Slack driver planning passed. Cases: ${cases.length}. Report: ${REPORT}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${report.error ?? "failed"}\n`);
  process.exit(1);
});
