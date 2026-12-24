import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";

import type { DecodedStatusPosts } from "../src/backend/messaging/messaging-helpers-native-types";
import { isAnswer } from "../src/backend/messaging/messaging-threads";
import type { MessageBody } from "../src/backend/messaging/messaging-types";

import { nativeInlineAdapter } from "../src/backend/native-request";

const callNative = nativeInlineAdapter("messaging/messaging-helpers", "openbot_native_messaging_helpers_v1");

const decodeStatusPostsNative = (text: string, connectionIds: ReadonlySet<string>): DecodedStatusPosts | undefined => callNative.decode("statusPostEntriesNative", { op: "decodeStatusPosts", text, connectionIds: [...connectionIds] });

const messagingHelpersNativeOperations = callNative.api;

const messagingHelpersOps = messagingHelpersNativeOperations;

const OUT = resolve(import.meta.dirname, "../.openbot-build/messaging-helpers-native-e2e");

function libraryFile():
  | "openbot_messaging_helpers.dll"
  | "libopenbot_messaging_helpers.dylib"
  | "libopenbot_messaging_helpers.so" {
  if (process.platform === "win32") return "openbot_messaging_helpers.dll";
  if (process.platform === "darwin") return "libopenbot_messaging_helpers.dylib";
  return "libopenbot_messaging_helpers.so";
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

function message(overrides: Partial<ConversationMessage>): ConversationMessage {
  return {
    id: "m1",
    author: "assistant",
    text: "answer text",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const CASES: readonly DecodeCase[] = [
  { name: "answer-basic", run: () => outcome(() => isAnswer(message({}))) },
  { name: "answer-commentary", run: () => outcome(() => isAnswer(message({ itemType: "commentary" }))) },
  { name: "answer-question", run: () => outcome(() => isAnswer(message({ itemType: "question_prompt" }))) },
  { name: "answer-blank-text", run: () => outcome(() => isAnswer(message({ text: "   " }))) },
  { name: "answer-user-author", run: () => outcome(() => isAnswer(message({ author: "user" }))) },
  { name: "answer-agent-message", run: () => outcome(() => isAnswer(message({ itemType: "agentMessage" }))) },

];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "answer-basic": { value: true },
  "answer-commentary": { value: false },
  "answer-question": { value: false },
  "answer-blank-text": { value: false },
  "answer-user-author": { value: false },
  "answer-agent-message": { value: true },
};

function compare(entry: DecodeCase): void {
  const pass = entry.name in EXPECTED && JSON.stringify(entry.run()) === JSON.stringify(EXPECTED[entry.name]);
  results.push({ name: entry.name, pass });
}

function buttonsNative(buttons: NonNullable<MessageBody["buttons"]>, styles: Record<string, string>) {
  return callNative.decode("buttonsNative", {
    op: "buttons",
    buttons: buttons.map((button) => ({
      customId: `openbot:${button.action}:${button.token}`,
      label: button.label,
      styleKey: button.style ?? null,
    })),
    styles,
  });
}

function directChecks(): void {
  let pass = true;
  try {

    assert.strictEqual(messagingHelpersOps.clipTextNative("short", 2000), "short");
    assert.strictEqual(messagingHelpersOps.clipTextNative("a".repeat(2000), 2000), "a".repeat(2000));
    assert.strictEqual(messagingHelpersOps.clipTextNative("a".repeat(2001), 2000), `${"a".repeat(1999)}…`);

    assert.strictEqual(
      messagingHelpersOps.trustedCdnUrlNative("https://cdn.discordapp.com", ["https://cdn.discordapp.com"]),
      true,
    );
    assert.strictEqual(
      messagingHelpersOps.trustedCdnUrlNative("https://evil.example", ["https://cdn.discordapp.com"]),
      false,
    );
    assert.strictEqual(messagingHelpersOps.trustedCdnUrlNative(null, ["https://cdn.discordapp.com"]), false);
    assert.deepStrictEqual(messagingHelpersOps.lookupFailureNative("api", "rate_limited"), {
      kind: "api",
      code: "rate_limited",
    });
    assert.deepStrictEqual(messagingHelpersOps.lookupFailureNative("connection", null), {
      kind: "connection",
      code: null,
    });
    assert.deepStrictEqual(messagingHelpersOps.lookupFailureNative("other", null), { kind: "other", code: null });
    assert.deepStrictEqual(
      messagingHelpersOps.responseMessagesNative({ messages: [{ a: 1 }, "junk", { b: 2 }, null] }),
      [{ a: 1 }, { b: 2 }],
    );
    assert.deepStrictEqual(messagingHelpersOps.responseMessagesNative({}), []);
    assert.strictEqual(
      messagingHelpersOps.isTeammateMessageNative({
        senderKind: "agent",
        senderAgentId: "a1",
        recipientAgentId: "a2",
        hasReplyTo: false,
        followsUp: false,
      }),
      true,
    );
    assert.strictEqual(
      messagingHelpersOps.isTeammateMessageNative({
        senderKind: "agent",
        senderAgentId: "a1",
        recipientAgentId: "a2",
        hasReplyTo: true,
        followsUp: false,
      }),
      false,
    );
    assert.strictEqual(
      messagingHelpersOps.isTeammateMessageNative({
        senderKind: "agent",
        senderAgentId: "a1",
        recipientAgentId: "a1",
        hasReplyTo: false,
        followsUp: false,
      }),
      false,
    );
    assert.strictEqual(
      messagingHelpersOps.isTeammateMessageNative({
        senderKind: "user",
        senderAgentId: "",
        recipientAgentId: "a2",
        hasReplyTo: false,
        followsUp: false,
      }),
      false,
    );
    assert.deepStrictEqual(
      buttonsNative(
        [
          { action: "accept", label: "Yes", token: "tok1", style: "primary" },
          { action: "decline", label: "No", token: "tok2", style: "danger" },
          { action: "stop", label: "Stop", token: "tok3" },
        ],
        { primary: "primary", danger: "danger" },
      )?.map((button) => button.style),
      ["primary", "danger", "secondary"],
    );
  } catch {
    pass = false;
  }
  results.push({ name: "direct-helper-checks", pass });
}

function mentionChecks(): void {
  let pass = true;
  try {

    assert.strictEqual(messagingHelpersOps.normalizeNameNative("  Ann\t\n Lee  "), "Ann Lee");
    assert.strictEqual(messagingHelpersOps.normalizeNameNative("single"), "single");
  } catch {
    pass = false;
  }
  results.push({ name: "mention-names-native", pass });
  pass = true;
  try {
    const text = JSON.stringify({
      version: 1,
      posts: {
        k1: {
          connectionId: "conn-1",
          target: { platformChannelId: "chan-1", replyThreadId: null },
          messageId: "m1",
          stopToken: "tok1",
          final: { answer: true, text: "done text", reaction: "done" },
        },
        k2: {
          connectionId: "conn-2",
          target: { platformChannelId: "chan-2", replyThreadId: "th-2" },
          messageId: null,
          stopToken: null,
        },
      },
      stops: {
        tok1: { linkId: "l1", authorId: "a1", connectionId: "conn-1" },
        tok2: { linkId: "l2", authorId: "a2", connectionId: "conn-2" },
      },
    });
    assert.deepStrictEqual(decodeStatusPostsNative(text, new Set(["conn-1"])), {
      posts: [
        [
          "k1",
          {
            connectionId: "conn-1",
            target: { platformChannelId: "chan-1", replyThreadId: null },
            messageId: "m1",
            stopToken: "tok1",
            final: { answer: true, text: "done text", reaction: "done" },
          },
        ],
      ],
      stops: [["tok1", { linkId: "l1", authorId: "a1", connectionId: "conn-1" }]],
    });
    assert.strictEqual(decodeStatusPostsNative("{bad json", new Set(["conn-1"])), undefined);
    assert.strictEqual(
      decodeStatusPostsNative(JSON.stringify({ version: 2, posts: {}, stops: {} }), new Set()),
      undefined,
    );
  } catch {
    pass = false;
  }
  results.push({ name: "decode-status-posts", pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_MESSAGING_HELPERS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `messaging helpers library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);
  directChecks();
  const spanishClip = (text: string, limit: number): unknown => callNative.select("text", { op: "clipText", text, limit });
  results.push({
    name: "spanish-clip",
    pass: spanishClip("canción “ñ” 😀", 40) === "canción “ñ” 😀" && spanishClip("año 😀 fin", 6) === "año …",
  });  mentionChecks();

  results.push({
    name: "service-final-post",
    pass:
      messagingHelpersOps.finalPostKindNative({
        type: "cancelled",
        status: "done",
        followUp: true,
        answerOnly: false,
        teammateRequest: false,
        hasAnswer: false,
        quietAnswer: false,
        teammateResult: false,
      })?.kind === "stopped" &&
      messagingHelpersOps.finalPostKindNative({
        type: "final",
        status: "failed",
        followUp: false,
        answerOnly: false,
        teammateRequest: false,
        hasAnswer: false,
        quietAnswer: false,
        teammateResult: false,
      })?.reaction === "failed" &&
      messagingHelpersOps.finalPostKindNative({
        type: "final",
        status: "done",
        followUp: false,
        answerOnly: false,
        teammateRequest: false,
        hasAnswer: true,
        quietAnswer: true,
        teammateResult: false,
      })?.kind === "none" &&
      messagingHelpersOps.finalPostKindNative({
        type: "final",
        status: "done",
        followUp: false,
        answerOnly: false,
        teammateRequest: false,
        hasAnswer: true,
        quietAnswer: false,
        teammateResult: false,
      })?.kind === "answer" &&
      messagingHelpersOps.finalPostKindNative({
        type: "final",
        status: "done",
        followUp: false,
        answerOnly: false,
        teammateRequest: false,
        hasAnswer: false,
        quietAnswer: false,
        teammateResult: false,
      })?.kind === "checkDelegated" &&
      messagingHelpersOps.linkTargetNative({ platformChannelId: "c1", threadKey: null })?.replyThreadId === null &&
      messagingHelpersOps.searchedNoteNative("old", 5) ===
        "old query and before searched only the newest 5 messages." &&
      messagingHelpersOps.tooLargePartsNative({ isError: true, code: "E1" })?.code === "E1",
  });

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
