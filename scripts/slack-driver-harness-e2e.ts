import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { SLACK_BOT_SCOPES } from "@openbot/contracts/slack-app";
import { Effect } from "effect";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { chunkMarkdown } from "../src/backend/messaging/messaging-chunks";
import type {
  ConnectionIdentity,
  InboundAction,
  InboundMessage,
  IngressDelivery,
  MessagingIngress,
  TransportSink,
} from "../src/backend/messaging/messaging-types";
import { slackDriver } from "../src/backend/messaging/slack/slack-driver";
import { nativeAdapter } from "../src/backend/native-request";

const callNative3 = nativeAdapter("messaging/slack/slack-render");
const { slackMrkdwnNative } = callNative3.api;

const SLACK_CHUNK_CHARACTERS = 3_900;

function slackChunks(text: string, limit = SLACK_CHUNK_CHARACTERS): string[] {
  return chunkMarkdown(text, limit);
}

const slackMrkdwn = (markdown: string, userMentions = false) => {
  const native = slackMrkdwnNative(markdown, userMentions, "```");
  if (native === undefined) throw new Error("Native operation is unavailable.");
  return native;
};

const OUT = resolve(import.meta.dirname, "../.openbot-build/slack-driver-harness-e2e");
const REPORT = join(OUT, "report.json");

interface Step {
  name: string;
  passed: boolean;
  detail?: unknown;
  error?: string;
}

const report: {
  steps: Step[];
  passed: boolean;
  unverified: string[];
  calls: Array<{ method: string; params: Record<string, string> }>;
} = {
  steps: [],
  passed: false,
  unverified: [
    "The real Slack Web API: a local fake HTTP server stands in for it.",
    "Uploads, rate-limit retries, and download paths are not covered.",
    "The Signal ingress socket: deliveries are fed to the transport directly.",
  ],
  calls: [],
};

async function step<T>(name: string, run: () => Promise<T>): Promise<T> {
  const entry: Step = { name, passed: false };
  report.steps.push(entry);
  try {
    const detail = await run();
    entry.detail = detail;
    entry.passed = true;
    return detail;
  } catch (error) {
    entry.error = error instanceof Error ? error.message : String(error);
    throw error;
  }
}

const HISTORY_MESSAGES = [
  { type: "message", user: "U2", text: "<@U3|x> first reply", ts: "1.5" },
  { type: "message", user: "UBOT", bot_id: "B1", text: "bot reply", ts: "1.6" },
  { type: "message", user: "U3", text: "second reply", ts: "1.7" },
];

let postCounter = 0;
let uploadOrigin = "";

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const server = Bun.serve({
    port: 0,
    async fetch(request) {
      const url = new URL(request.url);
      const method = url.pathname.replace(/^\/api\//u, "");
      const params = Object.fromEntries(new URLSearchParams(await request.text()));
      report.calls.push({ method, params });
      const json = (body: DynamicRecord) =>
        new Response(JSON.stringify(body), { headers: { "content-type": "application/json" } });
      switch (method) {
        case "auth.test":
          if ((request.headers.get("authorization") ?? "").includes("notabot")) {
            return json({ ok: true, team_id: "T1", team: "Test WS", user_id: "UBOT", scopes: [] });
          }
          return json({ ok: true, team_id: "T1", team: "Test WS", user_id: "UBOT", bot_id: "B1", scopes: [] });
        case "bots.info":
          return json({ ok: true, bot: { app_id: "A1", name: "OpenBot" } });
        case "users.info":
          if (params.user === "UPREC")
            return json({
              ok: true,
              user: {
                id: "UPREC",
                name: "user-name",
                real_name: "User Real",
                profile: { display_name: "  Display Name  ", real_name: "Profile Real" },
              },
            });
          if (params.user === "UPREC2")
            return json({
              ok: true,
              user: { id: "UPREC2", profile: { display_name: "   ", real_name: "  Real Profile  " } },
            });
          if (params.user === "UNOPROFILE") return json({ ok: true, user: { id: "UNOPROFILE" } });
          if (params.user === "UTEMP") return json({ ok: false, error: "internal_error" });
          if (params.user === "UPERM") return json({ ok: false, error: "user_not_found" });
          if (params.user === "UAUTH") return json({ ok: false, error: "invalid_auth" });
          return json({ ok: true, user: { id: params.user, profile: { display_name: `User ${params.user}` } } });
        case "chat.postMessage":
          postCounter += 1;
          return json({ ok: true, ts: `1700.${postCounter}` });
        case "chat.update":
          return json({ ok: true, ts: params.ts });
        case "chat.delete":
        case "chat.postEphemeral":
        case "reactions.remove":
          return json({ ok: true });
        case "reactions.add":
          if (params.name === "eyes") return json({ ok: false, error: "already_reacted" });
          return json({ ok: true });
        case "files.getUploadURLExternal":
          return json({ ok: true, upload_url: `${uploadOrigin}/upload-dest`, file_id: "F1" });
        case "files.completeUploadExternal":
          return json({ ok: true });
        case "/upload-dest":
          return new Response("ok");
        case "conversations.replies":
        case "conversations.history":
          return json({ ok: true, messages: HISTORY_MESSAGES, has_more: false });
        case "users.conversations":
          if (params.cursor === "page2") {
            return json({ ok: true, channels: [{ id: "C2", name: "two", is_private: true }] });
          }
          return json({
            ok: true,
            channels: [{ id: "C1", name: "one" }],
            response_metadata: { next_cursor: "page2" },
          });
        case "conversations.info":
          if (params.channel === "C404") return json({ ok: false, error: "channel_not_found" });
          return json({
            ok: true,
            channel: { id: params.channel, name: "general", is_member: true, is_private: false },
          });
        case "conversations.list":
          return json({
            ok: true,
            channels: [{ id: "C1", is_member: true }, { id: "C9" }],
            response_metadata: {},
          });
        case "conversations.join":
          return json({ ok: true });
        default:
          return json({ ok: true });
      }
    },
  });
  const origin = `http://127.0.0.1:${server.port}`;
  uploadOrigin = origin;

  try {
    const sinkMessages: InboundMessage[] = [];
    const sinkActions: InboundAction[] = [];
    const sinkStates: string[] = [];
    const sink: TransportSink = {
      state: (state) => sinkStates.push(state),
      message: (message) => sinkMessages.push(message),
      action: (action) => sinkActions.push(action),
      placeCreated: () => undefined,
      renamed: () => undefined,
    };
    const ingress: MessagingIngress = {
      acquire: () => () => undefined,
      state: () => "online",
      onState: (listener) => {
        listener("online");
        return () => undefined;
      },
      handle: () => undefined,
      reconnect: () => undefined,
      telegram: {
        available: () => true,
        call: () => Effect.die(new Error("unused")),
        download: () => Effect.die(new Error("unused")),
        upload: () => Effect.die(new Error("unused")),
      },
      discord: () => Effect.die(new Error("unused")),
      onDiscordRoutes: () => () => undefined,
      onLinkedRoutes: (_platform, listener) => {
        listener(null);
        return () => undefined;
      },
    };
    const driver = slackDriver({ origin, ingress });
    const adapter = driver.createAdapter(
      { botToken: "x-test-token" },
      { connectionId: "conn-1", rateLimited: () => undefined },
    );

    const identity: ConnectionIdentity = await step("identify", async () => {
      const identified = await runCauseEffect(adapter.identify());
      assert.equal(identified.workspaceId, "T1");
      assert.equal(identified.botUserId, "UBOT");
      assert.equal(identified.appId, "A1");
      assert.deepEqual(identified.missingScopes, [...SLACK_BOT_SCOPES]);
      return identified;
    });

    await step("identify-not-a-bot", async () => {
      const badAdapter = driver.createAdapter(
        { botToken: "xoxb-notabot" },
        { connectionId: "conn-bad", rateLimited: () => undefined },
      );
      try {
        await runCauseEffect(badAdapter.identify());
      } catch (error) {
        assert.ok(error instanceof Error && error.message.includes("not_a_bot_token"), String(error));
        return error.message;
      }
      assert.fail("identify with no bot_id should fail");
    });

    const transport = driver.createTransport({}, identity);
    assert.ok(transport.deliver, "transport deliver exists");
    transport.start(sink);
    const deliver = async (delivery: IngressDelivery) => {
      const effect = transport.deliver?.(delivery);
      assert.ok(effect, "transport deliver exists");
      const answer = await runCauseEffect(effect);
      return answer.status;
    };
    const eventsBody = (event: DynamicRecord) =>
      new TextEncoder().encode(
        JSON.stringify({
          type: "event_callback",
          team_id: "T1",
          api_app_id: "A1",
          event_id: `ev-${Math.random()}`,
          event,
        }),
      );

    await step("inbound-app-mention", async () => {
      const status = await deliver({
        platform: "slack",
        kind: "events",
        retryNum: null,
        body: eventsBody({
          type: "app_mention",
          channel: "C1",
          ts: "1.0",
          user: "U2",
          text: "<@UBOT> hello <@U3|x>",
        }),
      });
      assert.equal(status, 200);
      const message = sinkMessages.at(-1);
      assert.ok(message);
      assert.equal(message.dedupKey, "C1:1.0");
      assert.equal(message.mentioned, true);
      assert.deepEqual(message.mentionedUserIds, ["U3"]);
      assert.ok(message.text.includes("hello"));
      return { dedupKey: message.dedupKey, text: message.text };
    });

    await step("inbound-wrong-team-ignored", async () => {
      const before = sinkMessages.length;
      const body = JSON.stringify({
        type: "event_callback",
        api_app_id: "A1",
        event_id: "ev-wrong-team",
        team_id: "T-other",
        event: { type: "app_mention", channel: "C1", ts: "9.9", user: "U2", text: "<@UBOT> hi" },
      });
      const status = await deliver({
        platform: "slack",
        kind: "events",
        retryNum: null,
        body: new TextEncoder().encode(body),
      });
      assert.equal(status, 200);
      assert.equal(sinkMessages.length, before);
      return { ignored: true };
    });

    await step("inbound-action-accept", async () => {
      const payload = JSON.stringify({
        type: "block_actions",
        api_app_id: "A1",
        team: { id: "T1" },
        user: { id: "U9" },
        channel: { id: "C1" },
        message: { ts: "5.0", thread_ts: "5.0" },
        actions: [{ action_id: "openbot_accept", value: "tok1" }],
      });
      const status = await deliver({
        platform: "slack",
        kind: "interactivity",
        retryNum: null,
        body: new TextEncoder().encode(`payload=${encodeURIComponent(payload)}`),
      });
      assert.equal(status, 200);
      const action = sinkActions.at(-1);
      assert.ok(action);
      assert.equal(action.type, "approval");
      if (action.type === "approval") assert.equal(action.decision, "accept");
      assert.equal(action.token, "tok1");
      return { token: action.token };
    });

    const target = { platformChannelId: "C1", replyThreadId: "1.0" };
    await step("post-with-buttons", async () => {
      const before = report.calls.length;
      const messageId = await runCauseEffect(
        adapter.post(target, {
          text: "**bold** hi",
          buttons: [{ action: "accept", label: "OK", token: "tok1" }],
        }),
      );
      assert.equal(messageId, "1700.1");
      const call = report.calls.slice(before).find((entry) => entry.method === "chat.postMessage");
      assert.ok(call);
      assert.equal(call.params.channel, "C1");
      assert.equal(call.params.thread_ts, "1.0");
      assert.equal(call.params.text, slackMrkdwn("**bold** hi"));
      assert.equal(call.params.unfurl_links, "false");
      const parsedBlocks = JSON.parse(call.params.blocks ?? "[]");
      assert.ok(Array.isArray(parsedBlocks));
      const actionsBlock = parsedBlocks.find((block) => isDynamicRecord(block) && block.type === "actions");
      assert.ok(isDynamicRecord(actionsBlock));
      assert.ok(Array.isArray(actionsBlock.elements));
      const firstElement = actionsBlock.elements[0];
      assert.ok(isDynamicRecord(firstElement));
      assert.equal(firstElement.action_id, "openbot_accept");
      assert.equal(firstElement.value, "tok1");
      return { messageId, text: call.params.text };
    });

    await step("post-answer-chunks", async () => {
      const markdown = `# Title\n\n${"A long paragraph with **bold** text and a [link](https://example.com). ".repeat(80)}`;
      const before = report.calls.length;
      const firstId = await runCauseEffect(adapter.postAnswer(target, markdown, null));
      const sent = report.calls
        .slice(before)
        .filter((entry) => entry.method === "chat.postMessage")
        .map((entry) => entry.params.text ?? "");
      assert.deepEqual(sent, slackChunks(slackMrkdwn(markdown, true)));
      assert.ok(sent.length > 1);
      return { firstId, chunks: sent.length };
    });

    await step("edit-and-react", async () => {
      const before = report.calls.length;
      await runCauseEffect(adapter.edit(target, "1700.1", { text: "**new** text" }));
      await runCauseEffect(adapter.react(target, "1700.1", "done", true));
      await runCauseEffect(adapter.react(target, "1700.1", "done", false));
      const methods = report.calls.slice(before).map((entry) => entry.method);
      assert.deepEqual(methods, ["chat.update", "reactions.add", "reactions.remove"]);
      const update = report.calls.slice(before)[0];
      assert.equal(update?.params.text, slackMrkdwn("**new** text"));
      return { methods };
    });

    await step("post-private", async () => {
      const before = report.calls.length;
      await runCauseEffect(adapter.postPrivate(target, "U9", "secret note"));
      const call = report.calls.slice(before).find((entry) => entry.method === "chat.postEphemeral");
      assert.ok(call);
      assert.equal(call.params.user, "U9");
      assert.equal(call.params.text, slackMrkdwn("secret note"));
      return { text: call.params.text };
    });

    await step("history-entries", async () => {
      const entries = await runCauseEffect(adapter.history("C1", "1.0", null, "999.0"));
      assert.equal(entries.length, 2);
      assert.equal(entries[0]?.authorName, "User U2");
      assert.ok(entries[0]?.text.includes("first reply"));
      assert.equal(entries[1]?.authorName, "User U3");
      return entries;
    });

    await step("recent-thread", async () => {
      const recentEffect = adapter.recent?.("C1", "1.0", 10);
      assert.ok(recentEffect, "recent exists");
      const recent = await runCauseEffect(recentEffect);
      assert.equal(recent.messages.length, 3);
      assert.deepEqual(
        recent.messages.map((message) => message.authorName),
        ["User U2", "OpenBot", "User U3"],
      );
      return recent.messages.map((message) => message.id);
    });

    await step("recent-channel-limit", async () => {
      const recentEffect = adapter.recent?.("C1", null, 2);
      assert.ok(recentEffect, "recent exists");
      const recent = await runCauseEffect(recentEffect);
      assert.deepEqual(
        recent.messages.map((message) => message.id),
        ["1.6", "1.7"],
      );
      return recent.messages.map((message) => message.id);
    });

    await step("places-list", async () => {
      const placesEffect = adapter.places?.();
      assert.ok(placesEffect, "places exists");
      const before = report.calls.length;
      const result = await runCauseEffect(placesEffect);
      assert.deepEqual(result.places, [
        { id: "C1", name: "#one", kind: "channel" },
        { id: "C2", name: "#two", kind: "private" },
      ]);
      const pages = report.calls.slice(before).filter((entry) => entry.method === "users.conversations");
      assert.equal(pages.length, 2);
      return result.places;
    });

    await step("place-info", async () => {
      const placeEffect = adapter.place?.("C1");
      assert.ok(placeEffect, "place exists");
      assert.deepEqual(await runCauseEffect(placeEffect), { id: "C1", name: "#general", kind: "channel" });
      const missingEffect = adapter.place?.("C404");
      assert.ok(missingEffect, "place exists");
      assert.equal(await runCauseEffect(missingEffect), null);
      return { found: "C1", missing: "null" };
    });

    await step("join-public-places", async () => {
      const joinEffect = adapter.joinPublicPlaces?.();
      assert.ok(joinEffect, "joinPublicPlaces exists");
      const before = report.calls.length;
      await runCauseEffect(joinEffect);
      const joins = report.calls.slice(before).filter((entry) => entry.method === "conversations.join");
      assert.equal(joins.length, 1);
      assert.equal(joins[0]?.params.channel, "C9");
      return { joined: joins[0]?.params.channel };
    });

    await step("react-swallowed", async () => {
      const reactEffect = adapter.react?.(target, "1700.1", "received", true);
      assert.ok(reactEffect, "react exists");
      await runCauseEffect(reactEffect);
      return { swallowed: "already_reacted" };
    });

    await step("upload-files", async () => {
      const goodPath = join(OUT, "upload-note.txt");
      const emptyPath = join(OUT, "upload-empty.txt");
      await writeFile(goodPath, "file body");
      await writeFile(emptyPath, "");
      const uploadEffect = adapter.upload?.(target, [
        { path: goodPath, name: "note.txt", mimeType: "text/plain" },
        { path: emptyPath, name: "empty.txt", mimeType: "text/plain" },
      ]);
      assert.ok(uploadEffect, "upload exists");
      const before = report.calls.length;
      const result = await runCauseEffect(uploadEffect);
      assert.deepEqual(result.skipped, ["empty.txt"]);
      assert.equal(result.firstId, null);
      const calls = report.calls.slice(before);
      assert.ok(calls.some((entry) => entry.method === "/upload-dest"));
      const complete = calls.find((entry) => entry.method === "files.completeUploadExternal");
      assert.ok(complete);
      assert.equal(complete.params.channel_id, "C1");
      const completedFiles = JSON.parse(complete.params.files ?? "[]");
      assert.deepEqual(completedFiles, [{ id: "F1", title: "note.txt" }]);
      return result;
    });

    await step("remove", async () => {
      const before = report.calls.length;
      const removeEffect = adapter.remove?.(target, "1700.2");
      assert.ok(removeEffect, "remove exists");
      await runCauseEffect(removeEffect);
      const call = report.calls.slice(before).find((entry) => entry.method === "chat.delete");
      assert.ok(call);
      assert.equal(call.params.ts, "1700.2");
      return { ts: call.params.ts };
    });

    const authorNameCalls = (before: number, userId: string) =>
      report.calls.slice(before).filter((entry) => entry.method === "users.info" && entry.params.user === userId);

    await step("author-name-display-precedence", async () => {
      const before = report.calls.length;
      const name = await runCauseEffect(adapter.authorName("UPREC"));
      assert.equal(name, "Display Name");
      const calls = authorNameCalls(before, "UPREC");
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.params.user, "UPREC");
      return { name, requests: calls.length };
    });

    await step("author-name-real-name-fallback", async () => {
      const before = report.calls.length;
      const name = await runCauseEffect(adapter.authorName("UPREC2"));
      assert.equal(name, "Real Profile");
      const calls = authorNameCalls(before, "UPREC2");
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.params.user, "UPREC2");
      return { name, requests: calls.length };
    });

    await step("author-name-missing-profile", async () => {
      const before = report.calls.length;
      const name = await runCauseEffect(adapter.authorName("UNOPROFILE"));
      assert.equal(name, "UNOPROFILE");
      const calls = authorNameCalls(before, "UNOPROFILE");
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.params.user, "UNOPROFILE");
      return { name, requests: calls.length };
    });

    await step("author-name-temporary-evicts-cache", async () => {
      const before = report.calls.length;
      assert.equal(await runCauseEffect(adapter.authorName("UTEMP")), "UTEMP");
      assert.equal(await runCauseEffect(adapter.authorName("UTEMP")), "UTEMP");
      const calls = authorNameCalls(before, "UTEMP");
      assert.equal(calls.length, 2);
      return { requests: calls.length };
    });

    await step("author-name-permanent-cached", async () => {
      const before = report.calls.length;
      assert.equal(await runCauseEffect(adapter.authorName("UPERM")), "UPERM");
      assert.equal(await runCauseEffect(adapter.authorName("UPERM")), "UPERM");
      const calls = authorNameCalls(before, "UPERM");
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.params.user, "UPERM");
      return { requests: calls.length };
    });

    await step("author-name-invalid-auth", async () => {
      const before = report.calls.length;
      assert.equal(await runCauseEffect(adapter.authorName("UAUTH")), "UAUTH");
      assert.equal(await runCauseEffect(adapter.authorName("UAUTH")), "UAUTH");
      const calls = authorNameCalls(before, "UAUTH");
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.params.user, "UAUTH");
      return { requests: calls.length };
    });

    await runCauseEffect(transport.stop());
    report.passed = true;
  } finally {
    server.stop(true);
  }
}

main()
  .then(async () => {
    await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`);
    process.stdout.write(`Slack driver harness passed. Report: ${REPORT}\n`);
  })
  .catch(async (cause) => {
    report.passed = false;
    await mkdir(OUT, { recursive: true }).catch(() => undefined);
    await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
    process.stderr.write(`${cause instanceof Error ? cause.message : String(cause)}\n`);
    process.exit(1);
  });
