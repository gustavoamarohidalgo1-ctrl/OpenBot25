import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type {
  DiscordApiRequest,
  DiscordDelivery,
  DiscordHistoryMessage,
  DiscordInboundMessage,
} from "@openbot/contracts/signal-protocol/discord-api";
import { Effect } from "effect";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { discordDriver } from "../src/backend/messaging/discord/discord-driver";
import type {
  ConnectionIdentity,
  DiscordUploadFile,
  InboundAction,
  InboundMessage,
  MessagingAdapterError,
  MessagingIngress,
  TransportSink,
} from "../src/backend/messaging/messaging-types";
import { MessagingAdapterError as AdapterError, DiscordApiError } from "../src/backend/messaging/messaging-types";

const OUT = resolve(import.meta.dirname, "../.openbot-build/discord-driver-harness-e2e");
const REPORT = join(OUT, "report.json");

interface Step {
  name: string;
  passed: boolean;
  detail?: unknown;
  error?: string;
}

interface RecordedCall {
  request: DiscordApiRequest;
  fileBytes: number;
  fileMimeType: string;
}

const report: { steps: Step[]; passed: boolean; unverified: string[]; calls: RecordedCall[] } = {
  steps: [],
  passed: false,
  unverified: [
    "The real Discord API and Signal host: a fake ingress stands in for them.",
    "Attachment download over HTTPS: the CDN host check needs the real cdn.discordapp.com host.",
    "The Signal socket: deliveries are fed to the transport directly.",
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

const ATTACHMENT = {
  id: "7001",
  filename: "a.txt",
  contentType: "text/plain",
  size: 3,
  url: "https://cdn.discordapp.com/a.txt",
};

const THREAD_BATCH: DiscordHistoryMessage[] = [
  {
    id: "1000",
    authorId: "2001",
    authorName: "Ann",
    authorIsBot: false,
    content: "root text",
    replyToId: null,
    sentAt: "2026-01-01T00:00:00.000Z",
    attachments: [ATTACHMENT],
    embeds: [],
    forwarded: false,
  },
  {
    id: "1001",
    authorId: "9001",
    authorName: "openbot",
    authorIsBot: true,
    content: "bot answer",
    replyToId: "1000",
    sentAt: "2026-01-01T00:01:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  },
  {
    id: "1002",
    authorId: "2002",
    authorName: "Bob",
    authorIsBot: false,
    content: "<@2002> thanks",
    replyToId: "1001",
    sentAt: "2026-01-01T00:02:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  },
  {
    id: "1003",
    authorId: "2003",
    authorName: "Cat",
    authorIsBot: false,
    content: "unrelated",
    replyToId: "9999",
    sentAt: "2026-01-01T00:03:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  },
  {
    id: "1004",
    authorId: "9001",
    authorName: "openbot",
    authorIsBot: true,
    content: "bot stray",
    replyToId: "1001",
    sentAt: "2026-01-01T00:04:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  },
];

const VISIBLE_BATCH: DiscordHistoryMessage[] = [
  {
    id: "2000",
    authorId: "2001",
    authorName: "Ann",
    authorIsBot: false,
    content: "root text",
    replyToId: null,
    sentAt: "2026-01-01T00:00:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  },
  {
    id: "2001",
    authorId: "2001",
    authorName: "Ann",
    authorIsBot: false,
    content: "   ",
    replyToId: "2000",
    sentAt: "2026-01-01T00:01:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  },
  {
    id: "2002",
    authorId: "2001",
    authorName: "Ann",
    authorIsBot: false,
    content: "   ",
    replyToId: "2000",
    sentAt: "2026-01-01T00:02:00.000Z",
    attachments: [ATTACHMENT],
    embeds: [],
    forwarded: false,
  },
  {
    id: "2003",
    authorId: "9001",
    authorName: "openbot",
    authorIsBot: true,
    content: "bot answer",
    replyToId: "2000",
    sentAt: "2026-01-01T00:03:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  },
  {
    id: "2004",
    authorId: "2001",
    authorName: "Ann",
    authorIsBot: false,
    content: "",
    replyToId: "2000",
    sentAt: "2026-01-01T00:04:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: true,
  },
];

function makeMessages(startId: number, count: number, content: string): DiscordHistoryMessage[] {
  return Array.from({ length: count }, (_, index) => ({
    id: String(startId + index),
    authorId: "2001",
    authorName: "Ann",
    authorIsBot: false,
    content,
    replyToId: null,
    sentAt: "2026-01-01T00:00:00.000Z",
    attachments: [],
    embeds: [],
    forwarded: false,
  }));
}

const CHAIN_PAGE_1 = makeMessages(3000, 100, "filler").map((message) =>
  message.id === "3000"
    ? { ...message, content: "root text" }
    : message.id === "3050"
      ? { ...message, content: "mid text", replyToId: "3000" }
      : message,
);
const CHAIN_PAGE_2 = makeMessages(3100, 51, "filler").map((message) =>
  message.id === "3150" ? { ...message, content: "end text", replyToId: "3000" } : message,
);

const listPageCalls = new Map<string, number>();
function nextListPage(channelId: string): number {
  const page = (listPageCalls.get(channelId) ?? 0) + 1;
  listPageCalls.set(channelId, page);
  return page;
}

let postCounter = 5000;
const limitRetried = new Set<string>();

function fail(op: string, code: string, retryAfterMs?: number): Effect.Effect<never, MessagingAdapterError> {
  return Effect.fail(new AdapterError({ cause: new DiscordApiError(op, code, retryAfterMs) }));
}

function answerFor(request: DiscordApiRequest): DynamicRecord {
  switch (request.op) {
    case "createMessage":
      postCounter += 1;
      return { messageId: String(postCounter) };
    case "listMessages": {
      if (request.channelId === "3010") {
        if (request.after === "2999") return { messages: CHAIN_PAGE_1 };
        if (request.after === "3099") return { messages: CHAIN_PAGE_2 };
        return { messages: [] };
      }
      if (request.channelId === "3011") {
        const page = nextListPage(request.channelId);
        if (page === 1) return { messages: makeMessages(4000, 100, "   ") };
        if (page === 2) return { messages: [...makeMessages(4100, 1, "   "), ...makeMessages(4101, 1, "window one")] };
        if (page === 3) return { messages: makeMessages(4200, 1, "   ") };
        return { messages: [] };
      }
      if (request.channelId === "3013") {
        const page = nextListPage(request.channelId);
        if (page === 1) return { messages: makeMessages(6000, 1, "first window") };
        return { messages: makeMessages(6010 + (page - 2) * 100, 100, "   ") };
      }
      if (request.after === "999") return { messages: THREAD_BATCH };
      if (request.after === "1999") return { messages: VISIBLE_BATCH };
      const nextId = (BigInt(request.after) + 1n).toString();
      return {
        messages: [
          {
            id: nextId,
            authorId: "2001",
            authorName: "Ann",
            authorIsBot: false,
            content: "recent hi",
            replyToId: null,
            sentAt: "2026-01-01T00:05:00.000Z",
            attachments: [],
            embeds: [],
            forwarded: false,
          },
        ],
      };
    }
    case "upload":
      return { messageId: "9001" };
    case "member":
      return { name: `User ${request.userId}` };
    case "channel":
      return { name: "general" };
    case "listChannels":
      return {
        channels: [
          { id: "3001", name: "general", kind: "channel" },
          { id: "3002", name: "thread x", kind: "thread" },
        ],
        omitted: 2,
      };
    case "listRoles":
      return { roles: [{ id: "4001", name: "admin" }] };
    default:
      return {};
  }
}

function callsWithOp<T extends DiscordApiRequest["op"]>(
  calls: RecordedCall[],
  op: T,
): Array<Extract<DiscordApiRequest, { op: T }>> {
  return calls
    .map((call) => call.request)
    .filter((request): request is Extract<DiscordApiRequest, { op: T }> => request.op === op);
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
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
    discord: (request, decode, file?: DiscordUploadFile) => {
      report.calls.push({
        request,
        fileBytes: file?.bytes.length ?? 0,
        fileMimeType: file?.mimeType ?? "",
      });
      if (request.op === "createMessage" && request.content === "LIMITME" && !limitRetried.has("LIMITME")) {
        limitRetried.add("LIMITME");
        return fail("createMessage", "rate_limited", 10);
      }
      if (request.op === "createMessage" && request.content === "LIMITLONG" && !limitRetried.has("LIMITLONG")) {
        limitRetried.add("LIMITLONG");
        return fail("createMessage", "rate_limited", 61_000);
      }
      if (request.op === "createMessage" && request.content === "LIMITALWAYS") {
        return fail("createMessage", "rate_limited", 1);
      }
      if (request.op === "upload" && request.filename === "REFUSEME.txt") {
        return fail("upload", "channel_not_found");
      }
      if (request.op === "upload" && request.filename === "POSTEDME.txt") {
        return fail("upload", "discord_failed");
      }
      if (request.op === "upload" && request.filename === "HTTP5ME.txt") {
        return fail("upload", "http_500");
      }
      if (request.op === "editMessage" && request.content.startsWith("FAILME")) {
        return fail("editMessage", "discord_failed");
      }
      return Effect.succeed(decode(answerFor(request)));
    },
    onDiscordRoutes: (listener) => {
      listener(new Set(["G1"]));
      return () => undefined;
    },
    onLinkedRoutes: (_platform, listener) => {
      listener(null);
      return () => undefined;
    },
  };
  const driver = discordDriver({ ingress });
  const adapter = driver.createAdapter(
    { guildId: "G1", guildName: "Test Guild", appId: "9001" },
    { connectionId: "conn-1", rateLimited: () => undefined },
  );
  const target = { platformChannelId: "3001", replyThreadId: "1000" };

  const identity: ConnectionIdentity = await step("identify", async () => {
    const identified = await runCauseEffect(adapter.identify());
    assert.deepEqual(identified, {
      workspaceId: "G1",
      workspaceName: "Test Guild",
      botUserId: "9001",
      appId: "9001",
      missingScopes: [],
    });
    return identified;
  });

  await step("post-simple", async () => {
    const before = report.calls.length;
    const messageId = await runCauseEffect(adapter.post(target, { text: "hello" }));
    const created = callsWithOp(report.calls.slice(before), "createMessage");
    assert.equal(created.length, 1);
    assert.deepEqual(created[0], {
      op: "createMessage",
      guildId: "G1",
      channelId: "3001",
      content: "hello",
      replyTo: "1000",
      buttons: [],
    });
    return { messageId };
  });

  await step("post-buttons-embeds", async () => {
    const before = report.calls.length;
    await runCauseEffect(
      adapter.post(target, {
        text: "pick one",
        buttons: [
          { action: "accept", label: "OK", token: "tok1" },
          { action: "decline", label: "No", token: "tok2", style: "danger" },
        ],
        embeds: [{ title: "T", description: "D" }],
      }),
    );
    const created = callsWithOp(report.calls.slice(before), "createMessage");
    assert.equal(created.length, 1);
    assert.deepEqual(created[0]?.buttons, [
      { customId: "openbot:accept:tok1", label: "OK", style: "secondary" },
      { customId: "openbot:decline:tok2", label: "No", style: "danger" },
    ]);
    assert.deepEqual(created[0]?.embeds, [{ title: "T", description: "D" }]);
    return { buttons: created[0]?.buttons };
  });

  await step("post-clip", async () => {
    const before = report.calls.length;
    await runCauseEffect(adapter.post(target, { text: "x".repeat(2005) }));
    const created = callsWithOp(report.calls.slice(before), "createMessage");
    assert.equal(created[0]?.content.length, 2000);
    assert.ok(created[0]?.content.endsWith("…"));
    return { length: created[0]?.content.length };
  });

  await step("edit-and-react", async () => {
    const before = report.calls.length;
    const edited = await runCauseEffect(adapter.edit(target, "5001", { text: "edited" }));
    assert.equal(edited, "5001");
    const reactEffect = adapter.react?.(target, "5001", "done", true);
    assert.ok(reactEffect, "react exists");
    await runCauseEffect(reactEffect);
    const emojiEffect = adapter.addEmoji?.(target, "5001", "🔥");
    assert.ok(emojiEffect, "addEmoji exists");
    await runCauseEffect(emojiEffect);
    const calls = report.calls.slice(before);
    const edit = callsWithOp(calls, "editMessage")[0];
    assert.equal(edit?.content, "edited");
    assert.deepEqual(
      callsWithOp(calls, "react").map((entry) => entry.emoji),
      ["✅", "🔥"],
    );
    return { edited };
  });

  await step("post-private", async () => {
    const before = report.calls.length;
    await runCauseEffect(adapter.postPrivate(target, "2001", "secret note"));
    assert.equal(callsWithOp(report.calls.slice(before), "interactionReply").length, 0);
    const withHandle = adapter.postPrivate?.(target, "2001", "secret note", "int-1");
    assert.ok(withHandle, "postPrivate exists");
    await runCauseEffect(withHandle);
    const replies = callsWithOp(report.calls.slice(before), "interactionReply");
    assert.equal(replies.length, 1);
    assert.equal(replies[0]?.interactionId, "int-1");
    assert.equal(replies[0]?.content, "secret note");
    return { replies: replies.length };
  });

  await step("post-answer-chunks", async () => {
    const before = report.calls.length;
    const firstId = await runCauseEffect(adapter.postAnswer(target, "a".repeat(5000), null));
    const created = callsWithOp(report.calls.slice(before), "createMessage");
    assert.ok(created.length >= 3, `expected at least 3 chunks, got ${created.length}`);
    assert.ok(created.every((entry) => entry.content.length <= 2000));
    return { firstId, chunks: created.length };
  });

  await step("post-answer-replace", async () => {
    const before = report.calls.length;
    const replaced = await runCauseEffect(adapter.postAnswer(target, "short answer", "8001"));
    assert.equal(replaced, "8001");
    assert.equal(callsWithOp(report.calls.slice(before), "editMessage").length, 1);
    const failedId = await runCauseEffect(adapter.postAnswer(target, "FAILME answer", "8002"));
    assert.notEqual(failedId, "8002");
    const tail = report.calls.slice(before);
    assert.equal(callsWithOp(tail, "deleteMessage").length, 1);
    return { replaced, failedId };
  });

  await step("rate-limited-retry", async () => {
    const before = report.calls.length;
    const messageId = await runCauseEffect(adapter.post(target, { text: "LIMITME" }));
    const attempts = callsWithOp(report.calls.slice(before), "createMessage").filter(
      (entry) => entry.content === "LIMITME",
    );
    assert.equal(attempts.length, 2);
    return { messageId, attempts: attempts.length };
  });

  await step("rate-limited-too-long", async () => {
    const before = report.calls.length;
    let failure: unknown;
    try {
      await runCauseEffect(adapter.post(target, { text: "LIMITLONG" }));
    } catch (error) {
      failure = error;
    }
    assert.ok(failure instanceof DiscordApiError && failure.code === "rate_limited", String(failure));
    const attempts = callsWithOp(report.calls.slice(before), "createMessage").filter(
      (entry) => entry.content === "LIMITLONG",
    );
    assert.equal(attempts.length, 1);
    return { code: failure.code, attempts: attempts.length };
  });

  await step("rate-limited-exhausted", async () => {
    const before = report.calls.length;
    let failure: unknown;
    try {
      await runCauseEffect(adapter.post(target, { text: "LIMITALWAYS" }));
    } catch (error) {
      failure = error;
    }
    assert.ok(failure instanceof DiscordApiError && failure.code === "rate_limited", String(failure));
    const attempts = callsWithOp(report.calls.slice(before), "createMessage").filter(
      (entry) => entry.content === "LIMITALWAYS",
    );
    assert.equal(attempts.length, 4);
    return { code: failure.code, attempts: attempts.length };
  });

  await step("history-thread", async () => {
    const entries = await runCauseEffect(adapter.history("3001", "1000", null, "9999"));
    assert.deepEqual(
      entries.map((entry) => entry.id),
      ["1000", "1002"],
    );
    assert.equal(entries[0]?.authorName, "Ann");
    assert.equal(entries[0]?.files?.[0]?.name, "a.txt");
    assert.ok(entries[1]?.text.includes("@User 2002"), entries[1]?.text);
    return entries;
  });

  await step("history-preceding", async () => {
    const epochMs = 1_420_070_400_000n;
    const nowMs = BigInt(Date.now());
    const beforeId = ((nowMs - epochMs) << 22n).toString();
    const expectedId = ((nowMs - 900_000n - epochMs) << 22n).toString();
    const entries = await runCauseEffect(adapter.history("3001", beforeId, null, beforeId));
    assert.deepEqual(
      entries.map((entry) => entry.id),
      [expectedId],
    );
    assert.equal(entries[0]?.text, "recent hi");
    return entries.map((entry) => entry.id);
  });

  await step("recent-thread", async () => {
    const recentEffect = adapter.recent?.("3001", "1000", 10);
    assert.ok(recentEffect, "recent exists");
    const recent = await runCauseEffect(recentEffect);
    assert.deepEqual(
      recent.messages.map((message) => message.id),
      ["1000", "1001", "1002"],
    );
    assert.equal(recent.messages[1]?.authorName, "openbot (bot)");
    return recent.messages.map((message) => message.id);
  });

  await step("recent-channel", async () => {
    const recentEffect = adapter.recent?.("3001", null, 10);
    assert.ok(recentEffect, "recent exists");
    const before = report.calls.length;
    const recent = await runCauseEffect(recentEffect);
    assert.equal(recent.messages.length, 1);
    assert.equal(recent.messages[0]?.text, "recent hi");
    const reads = callsWithOp(report.calls.slice(before), "listMessages");
    assert.equal(reads.length, 3);
    return { reads: reads.length };
  });

  await step("history-chain-pages", async () => {
    const before = report.calls.length;
    const entries = await runCauseEffect(adapter.history("3010", "3000", null, "999999"));
    assert.deepEqual(
      entries.map((entry) => entry.id),
      ["3000", "3050", "3150"],
    );
    const reads = callsWithOp(report.calls.slice(before), "listMessages");
    assert.deepEqual(
      reads.map((read) => read.after),
      ["2999", "3099"],
    );
    return entries.map((entry) => entry.id);
  });

  await step("recent-windows-none", async () => {
    const recentEffect = adapter.recent?.("3011", null, 2);
    assert.ok(recentEffect, "recent exists");
    const before = report.calls.length;
    const recent = await runCauseEffect(recentEffect);
    assert.equal(recent.messages.length, 0);
    assert.ok(recent.note?.includes("no messages"), recent.note);
    const reads = callsWithOp(report.calls.slice(before), "listMessages");
    assert.equal(reads.length, 4);
    assert.equal(reads[1]?.after, "4099");
    return { ids: recent.messages.map((message) => message.id), note: recent.note, reads: reads.length };
  });

  await step("recent-call-budget-retention", async () => {
    const recentEffect = adapter.recent?.("3013", null, 10);
    assert.ok(recentEffect, "recent exists");
    const before = report.calls.length;
    const recent = await runCauseEffect(recentEffect);
    assert.deepEqual(
      recent.messages.map((message) => message.id),
      ["6000"],
    );
    const reads = callsWithOp(report.calls.slice(before), "listMessages");
    assert.equal(reads.length, 6);
    return recent.messages.map((message) => message.id);
  });

  await step("recent-visible-filter", async () => {
    const recentEffect = adapter.recent?.("3001", "2000", 10);
    assert.ok(recentEffect, "recent exists");
    const recent = await runCauseEffect(recentEffect);
    assert.deepEqual(
      recent.messages.map((message) => message.id),
      ["2000", "2002", "2003", "2004"],
    );
    return recent.messages.map((message) => message.id);
  });

  await step("history-visible-after", async () => {
    const entries = await runCauseEffect(adapter.history("3001", "2000", "2002", "9999"));
    assert.deepEqual(
      entries.map((entry) => entry.id),
      ["2004"],
    );
    return entries.map((entry) => entry.id);
  });

  await step("places-and-names", async () => {
    const placesEffect = adapter.places?.();
    assert.ok(placesEffect, "places exists");
    const places = await runCauseEffect(placesEffect);
    assert.deepEqual(places.places, [
      { id: "3001", name: "#general", kind: "channel" },
      { id: "3002", name: "thread x", kind: "thread" },
    ]);
    assert.ok(places.note?.includes("2 more places"), places.note);
    const memberCallsBefore = callsWithOp(report.calls, "member").length;
    const name = await runCauseEffect(adapter.authorName("2002"));
    assert.equal(name, "User 2002");
    const memberCallsAfter = callsWithOp(report.calls, "member").length;
    assert.equal(memberCallsAfter, memberCallsBefore);
    const placeName = await runCauseEffect(adapter.placeName("3001"));
    assert.equal(placeName, "#general");
    return places.places;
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
    const uploads = callsWithOp(report.calls.slice(before), "upload");
    assert.equal(uploads.length, 1);
    assert.equal(uploads[0]?.filename, "note.txt");
    const recorded = report.calls.slice(before).find((entry) => entry.request.op === "upload");
    assert.equal(recorded?.fileBytes, 9);
    assert.equal(recorded?.fileMimeType, "text/plain");
    return result;
  });

  await step("post-file-with-text-ok", async () => {
    const path = join(OUT, "post-file.txt");
    await writeFile(path, "file body");
    const effect = adapter.postFileWithText?.(target, "hello", { path, name: "OKFILE.txt", mimeType: "text/plain" });
    assert.ok(effect, "postFileWithText exists");
    const id = await runCauseEffect(effect);
    assert.equal(id, "9001");
    return id;
  });

  await step("post-file-with-text-refused", async () => {
    const path = join(OUT, "post-file-refused.txt");
    await writeFile(path, "file body");
    const effect = adapter.postFileWithText?.(target, "hello", { path, name: "REFUSEME.txt", mimeType: "text/plain" });
    assert.ok(effect, "postFileWithText exists");
    const before = report.calls.length;
    const id = await runCauseEffect(effect);
    assert.equal(id, null);
    const attempts = callsWithOp(report.calls.slice(before), "upload").filter(
      (entry) => entry.filename === "REFUSEME.txt",
    );
    assert.equal(attempts.length, 1);
    return { id, attempts: attempts.length };
  });

  await step("post-file-with-text-possibly-posted", async () => {
    const path = join(OUT, "post-file-posted.txt");
    await writeFile(path, "file body");
    const effect = adapter.postFileWithText?.(target, "hello", { path, name: "POSTEDME.txt", mimeType: "text/plain" });
    assert.ok(effect, "postFileWithText exists");
    let failure: unknown;
    try {
      await runCauseEffect(effect);
    } catch (error) {
      failure = error;
    }
    assert.ok(failure instanceof DiscordApiError && failure.code === "discord_failed", String(failure));
    return { code: failure.code };
  });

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
  const transport = driver.createTransport({}, identity);
  assert.ok(transport.deliver, "transport deliver exists");
  transport.start(sink);

  await step("inbound-message", async () => {
    const message: DiscordInboundMessage = {
      id: "5001",
      channelId: "3001",
      authorId: "2001",
      authorName: "Ann",
      authorRoleIds: null,
      content: "<@9001> hello there",
      replyTo: null,
      attachments: [],
      sentAt: "2026-01-01T00:00:00.000Z",
    };
    const delivery: DiscordDelivery = { kind: "message", message };
    const effect = transport.deliver?.({ platform: "discord", delivery });
    assert.ok(effect, "transport deliver exists");
    const answer = await runCauseEffect(effect);
    assert.equal(answer.status, 200);
    const received = sinkMessages.at(-1);
    assert.ok(received);
    assert.equal(received.authorId, "2001");
    assert.ok(received.text.includes("hello there"), received.text);
    return { text: received.text };
  });

  await step("inbound-interaction", async () => {
    const delivery: DiscordDelivery = {
      kind: "interaction",
      interaction: {
        id: "7001",
        channelId: "3001",
        messageId: "5001",
        replyToId: null,
        userId: "2001",
        customId: "openbot:accept:tok9",
      },
    };
    const effect = transport.deliver?.({ platform: "discord", delivery });
    assert.ok(effect, "transport deliver exists");
    const answer = await runCauseEffect(effect);
    assert.equal(answer.status, 200);
    const action = sinkActions.at(-1);
    assert.ok(action);
    assert.equal(action.type, "approval");
    if (action.type === "approval") assert.equal(action.decision, "accept");
    assert.equal(action.token, "tok9");
    return { token: action.token };
  });

  await runCauseEffect(transport.stop());
  report.passed = true;
}

main()
  .then(async () => {
    await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`);
    process.stdout.write(`Discord driver harness passed. Report: ${REPORT}\n`);
  })
  .catch(async (cause) => {
    report.passed = false;
    await mkdir(OUT, { recursive: true }).catch(() => undefined);
    await writeFile(REPORT, `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
    process.stderr.write(`${cause instanceof Error ? cause.message : String(cause)}\n`);
    process.exit(1);
  });
