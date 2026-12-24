import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { speechTextFromMarkdown } from "@openbot/contracts/speech-text";
import { nativeLibrary } from "../src/backend/native-request";

const voice = nativeLibrary("agent/live-voice-classify");
const ops = (op: string, input: object = {}) => voice({ op, ...input })?.value;

const outDir = join(import.meta.dir, "..", ".openbot-build", "live-voice-logic-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
  readonly expected?: string;
  readonly actual?: string;
}

function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonical).join(",")}]`;
  if (value !== null && typeof value === "object") {
    return `{${Object.entries(value)
      .sort(([left], [right]) => left.localeCompare(right))
      .map(([key, entry]) => `${JSON.stringify(key)}:${canonical(entry)}`)
      .join(",")}}`;
  }
  return JSON.stringify(value);
}

const results: CaseResult[] = [];
function push(native: unknown, expected: unknown): void {
  const pass = native !== undefined && canonical(native) === canonical(expected);
  results.push({
    name: `case-${results.length}`,
    pass,
    nativeUsed: native !== undefined,
    ...(pass ? {} : { expected: canonical(expected), actual: native === undefined ? "undefined" : canonical(native) }),
  });
}

const summaryRules =
  "its most important facts in 150 words or fewer, in the language of the answer. " +
  "Use only facts from the answer, and never add or change one. " +
  "Write plain sentences without links, lists, formatting or code. " +
  "End with one sentence that says that the full answer is in the chat. ";
const relayInstructions =
  "You relay requests. For every user request, call ask_agent exactly once with the user's complete request " +
  "in the user's own words, as the transcript gives them. Do not shorten or summarize it, and add no question of your own. " +
  "Never answer on your own. The tool result is the agent's answer, and a voice says your reply aloud. " +
  "If the first line of the result is [long answer], the answer is too long for the voice: reply with " +
  summaryRules +
  "If the result has no such first line, your reply is the complete result, word for word and nothing else: " +
  "do not shorten it, and do not change its form.";

push(ops("relayRequest", { text: "plain text" }), "plain text");
push(
  ops("relayRequest", { text: "before <realtime_delegation><source>x</source><input>first</input></realtime_delegation> " +
      "<realtime_delegation><input> second &amp; &lt;tag&gt; </input></realtime_delegation> after" }),
  "second & <tag>",
);
push(
  ops("relayRequest", { text: "<realtime_delegation><input>   </input></realtime_delegation>" }),
  "<realtime_delegation><input>   </input></realtime_delegation>",
);

push(
  ops("liveRequestAction", {
    method: "item/tool/call",
    threadId: "t1",
    params: { threadId: "t1", namespace: "openbot", tool: "ask_agent", arguments: { request: " hi " } },
  }),
  { kind: "proceed", request: "hi" },
);
push(
  ops("liveRequestAction", {
    method: "item/tool/call",
    threadId: "t1",
    params: {
      threadId: "t1",
      namespace: "openbot",
      tool: "ask_agent",
      arguments: { request: "<realtime_delegation><input>do &lt;it&gt;</input></realtime_delegation>" },
    },
  }),
  { kind: "proceed", request: "do <it>" },
);
push(
  ops("liveRequestAction", {
    method: "other",
    threadId: null,
    params: { threadId: null, namespace: "openbot", tool: "ask_agent", arguments: { request: "hi" } },
  }),
  { kind: "respondError", error: { code: -32601, message: "Live voice answers only ask_agent." } },
);
push(
  ops("liveRequestAction", {
    method: "item/tool/call",
    threadId: "t1",
    params: { threadId: "t2", namespace: "openbot", tool: "ask_agent", arguments: { request: "hi" } },
  }),
  { kind: "respondError", error: { code: -32601, message: "Live voice answers only ask_agent." } },
);
push(
  ops("liveRequestAction", {
    method: "item/tool/call",
    threadId: "t1",
    params: { threadId: "t1", namespace: "other", tool: "ask_agent", arguments: { request: "hi" } },
  }),
  { kind: "respondError", error: { code: -32601, message: "Live voice answers only ask_agent." } },
);
push(
  ops("liveRequestAction", {
    method: "item/tool/call",
    threadId: "t1",
    params: { threadId: "t1", namespace: "openbot", tool: "other", arguments: { request: "hi" } },
  }),
  { kind: "respondError", error: { code: -32601, message: "Live voice answers only ask_agent." } },
);
push(
  ops("liveRequestAction", {
    method: "item/tool/call",
    threadId: "t1",
    params: { threadId: "t1", namespace: "openbot", tool: "ask_agent", arguments: { request: "   " } },
  }),
  {
    kind: "emptyText",
    result: { contentItems: [{ type: "inputText", text: "The request is empty." }], success: false },
  },
);

push(
  ops("liveNotificationAction", {
    hasSession: false,
    method: "thread/realtime/sdp",
    threadId: "t1",
    params: { threadId: "t1", sdp: "v=0" },
    userSpoke: false,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 0,
  }),
  { kind: "ignore" },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/sdp",
    threadId: "t1",
    params: { threadId: "t1", sdp: "v=0" },
    userSpoke: false,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 0,
  }),
  { kind: "sdp", sdp: "v=0" },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/error",
    threadId: "t1",
    params: { threadId: "t1", message: "status 401 Unauthorized" },
    userSpoke: false,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 0,
  }),
  { kind: "error", message: "status 401 Unauthorized" },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/closed",
    threadId: "t1",
    params: { threadId: "t1" },
    userSpoke: false,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 0,
  }),
  { kind: "closed", reason: null },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/transcript/delta",
    threadId: "t1",
    params: { threadId: "t1", role: "user", delta: "hel" },
    userSpoke: false,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 0,
  }),
  {
    kind: "transcript",
    role: "user",
    final: false,
    text: "hel",
    emit: true,
    userSpoke: true,
    heard: null,
    shiftHeard: false,
    userLine: { action: "append", startNew: true, text: "hel" },
  },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/transcript/delta",
    threadId: "t1",
    params: { threadId: "t1", role: "user", delta: "lo" },
    userSpoke: true,
    userLineGiven: false,
    hasUserLine: true,
    heardLength: 3,
  }),
  {
    kind: "transcript",
    role: "user",
    final: false,
    text: "lo",
    emit: true,
    userSpoke: true,
    heard: null,
    shiftHeard: false,
    userLine: { action: "append", startNew: false, text: "lo" },
  },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/transcript/done",
    threadId: "t1",
    params: { threadId: "t1", role: "user", text: "  hello  " },
    userSpoke: false,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 20,
  }),
  {
    kind: "transcript",
    role: "user",
    final: true,
    text: "  hello  ",
    emit: true,
    userSpoke: true,
    heard: { role: "user", text: "hello" },
    shiftHeard: true,
    userLine: { action: "finish", complete: false, incrementUserLines: true },
  },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/transcript/done",
    threadId: "t1",
    params: { threadId: "t1", role: "user", text: "again" },
    userSpoke: true,
    userLineGiven: true,
    hasUserLine: true,
    heardLength: 2,
  }),
  {
    kind: "transcript",
    role: "user",
    final: true,
    text: "again",
    emit: true,
    userSpoke: true,
    heard: null,
    shiftHeard: false,
    userLine: { action: "finish", complete: true, incrementUserLines: false },
  },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/transcript/done",
    threadId: "t1",
    params: { threadId: "t1", role: "assistant", text: "reply" },
    userSpoke: true,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 1,
  }),
  {
    kind: "transcript",
    role: "assistant",
    final: true,
    text: "reply",
    emit: true,
    userSpoke: true,
    heard: { role: "assistant", text: "reply" },
    shiftHeard: false,
    userLine: { action: "none" },
  },
);
push(
  ops("liveNotificationAction", {
    hasSession: true,
    method: "thread/realtime/transcript/delta",
    threadId: "t1",
    params: { threadId: "t1", role: "other", delta: "x" },
    userSpoke: false,
    userLineGiven: false,
    hasUserLine: false,
    heardLength: 0,
  }),
  { kind: "ignore" },
);

const queuedNotice =
  "Your request is in the queue. The agent is still working on an earlier request. " +
  "You hear the answer when the agent finishes.";
push(
  ops("prepareSend", {
    active: true,
    pendingText: " partial ",
    heard: [
      { role: "user", text: "first" },
      { role: "assistant", text: "reply" },
    ],
    text: "hello",
    lastAsk: null,
    userLines: 0,
  }),
  {
    taken: true,
    partial: { role: "user", text: "partial" },
    said: "first\npartial",
    sent: "hello",
    shown: "first\npartial",
    words: ["hello"],
    repeated: false,
    queuedNotice,
  },
);
push(
  ops("prepareSend", {
    active: true,
    pendingText: "   ",
    heard: [{ role: "assistant", text: "reply" }],
    text: "hello",
    lastAsk: null,
    userLines: 0,
  }),
  {
    taken: true,
    partial: null,
    said: "",
    sent: "hello",
    shown: "hello",
    words: ["hello"],
    repeated: false,
    queuedNotice,
  },
);
push(
  ops("prepareSend", {
    active: false,
    pendingText: null,
    heard: [{ role: "user", text: "new speech" }],
    text: "same request",
    lastAsk: { words: ["same request"], userLines: 1, deliveryId: "d1" },
    userLines: 2,
  }),
  {
    taken: false,
    partial: null,
    said: "new speech",
    sent: "new speech",
    shown: "new speech",
    words: ["same request", "new speech"],
    repeated: true,
    queuedNotice,
  },
);
push(
  ops("prepareSend", {
    active: false,
    pendingText: null,
    heard: [{ role: "user", text: "new speech" }],
    text: "Hello, WORLD!",
    lastAsk: { words: ["hello world"], userLines: 2, deliveryId: "d1" },
    userLines: 2,
  }),
  {
    taken: false,
    partial: null,
    said: "new speech",
    sent: "Hello, WORLD!",
    shown: "new speech",
    words: ["hello world"],
    repeated: false,
    queuedNotice,
  },
);
push(
  ops("prepareSend", {
    active: false,
    pendingText: null,
    heard: [],
    text: "Hello",
    lastAsk: null,
    userLines: 0,
  }),
  {
    taken: false,
    partial: null,
    said: "",
    sent: "Hello",
    shown: "Hello",
    words: ["hello"],
    repeated: false,
    queuedNotice,
  },
);

push(
  ops("repeatedAsk", { lastUserLines: 2, userLines: 2, lastWords: ["hello world"], text: "Hello, WORLD!" }),
  true,
);
push(ops("repeatedAsk", { lastUserLines: 1, userLines: 2, lastWords: ["hello world"], text: "Hello WORLD" }), false);
push(ops("repeatedAsk", { lastUserLines: 2, userLines: 2, lastWords: ["other"], text: "Hello WORLD" }), false);

push(
  ops("answerSettled", {
    hasRequestId: true,
    reply: { success: false, text: "No" },
    answeredTurns: [],
  }),
  { respond: true, responseSuccess: false, responseText: "No", saySpeech: false },
);
push(
  ops("answerSettled", {
    hasRequestId: true,
    reply: { success: false, text: "No", turnId: "turn1" },
    answeredTurns: ["turn1"],
  }),
  {
    respond: true,
    responseSuccess: true,
    responseText: "The agent answered this request together with the previous one.",
    saySpeech: false,
  },
);
push(
  ops("answerSettled", {
    hasRequestId: false,
    reply: { success: true, text: "Yes", turnId: "turn1" },
    answeredTurns: ["turn1"],
  }),
  { respond: false, responseSuccess: true, responseText: "Yes", saySpeech: false },
);
push(
  ops("answerSettled", {
    hasRequestId: false,
    reply: { success: true, text: "Yes", turnId: "turn2" },
    answeredTurns: [],
  }),
  { respond: false, responseSuccess: true, responseText: "Yes", saySpeech: true },
);

const narrationMessage = {
  id: "item:assistant:1",
  turnId: "turn1",
  author: "assistant",
  itemType: "commentary",
  status: "completed",
  createdAt: "2026-01-01T00:00:00.000Z",
  text: "Hello   world",
};
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: narrationMessage,
    alreadyRead: false,
    provider: "claude",
    createdAtMs: 1000,
    since: 500,
    texts: [],
  }),
  { eligible: true, show: true, key: "Hello world" },
);
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: narrationMessage,
    alreadyRead: false,
    provider: "claude",
    createdAtMs: 1000,
    since: 500,
    texts: ["Hello world"],
  }),
  { eligible: true, show: false, key: null },
);
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: narrationMessage,
    alreadyRead: false,
    provider: "claude",
    createdAtMs: 100,
    since: 500,
    texts: [],
  }),
  { eligible: true, show: false, key: null },
);
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: narrationMessage,
    alreadyRead: true,
    provider: "claude",
    createdAtMs: 1000,
    since: 500,
    texts: [],
  }),
  { eligible: false, show: false, key: null },
);
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: { ...narrationMessage, author: "user" },
    alreadyRead: false,
    provider: "claude",
    createdAtMs: 1000,
    since: 500,
    texts: [],
  }),
  { eligible: false, show: false, key: null },
);
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: { ...narrationMessage, id: "msg_abc123" },
    alreadyRead: false,
    provider: "codex",
    createdAtMs: 1000,
    since: 500,
    texts: [],
  }),
  { eligible: true, show: true, key: "Hello world" },
);
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: { ...narrationMessage, id: "msg_abc123" },
    alreadyRead: false,
    provider: "claude",
    createdAtMs: 1000,
    since: 500,
    texts: [],
  }),
  { eligible: false, show: false, key: null },
);
push(
  ops("narrationMessage", {
    turnId: "turn1",
    message: { ...narrationMessage, text: "a" },
    alreadyRead: false,
    provider: "claude",
    createdAtMs: 1000,
    since: 500,
    texts: [],
  }),
  { eligible: true, show: false, key: null },
);
push(
  ops("narrationMessage", {
    turnId: "turn2",
    message: narrationMessage,
    alreadyRead: false,
    provider: "claude",
    createdAtMs: 1000,
    since: 500,
    texts: [],
  }),
  { eligible: false, show: false, key: null },
);

const setup = voice.read<{ thread: DynamicRecord; codeMode: DynamicRecord }>("record", { op: "relaySetup" });
push(setup === undefined ? undefined : setup.thread.ephemeral, true);
push(setup === undefined ? undefined : setup.thread.persistSession, false);
push(setup === undefined ? undefined : setup.thread.sandbox, "read-only");
push(setup === undefined ? undefined : setup.thread.approvalPolicy, "never");
push(setup === undefined ? undefined : setup.thread.baseInstructions, relayInstructions);
push(
  setup === undefined ? undefined : Array.isArray(setup.thread.dynamicTools) ? setup.thread.dynamicTools.length : null,
  1,
);
push(setup === undefined ? undefined : setup.codeMode, { enabled: false, direct_only_tool_namespaces: ["openbot"] });

const startParams = voice.read<DynamicRecord>("record", {
  op: "realtimeStartParams",
  threadId: "t1",
  sdp: "v=0",
  personality: "P",
  voice: "cove",
});
push(startParams, {
  threadId: "t1",
  outputModality: "audio",
  transport: { type: "webrtc", sdp: "v=0" },
  version: "v3",
  includeStartupContext: false,
  initialItems: [{ role: "developer", text: "P" }],
  delegationAckFiller: false,
  voice: "cove",
});
const startParamsNoVoice = voice.read<DynamicRecord>("record", {
  op: "realtimeStartParams",
  threadId: "t1",
  sdp: "v=0",
  personality: "P",
  voice: null,
});
push(startParamsNoVoice?.voice ?? null, null);
push(startParamsNoVoice && Object.hasOwn(startParamsNoVoice, "voice"), false);

const markdownCases = [
  "",
  "Hello world",
  "Hello **bold** and __strong__ and ~~strike~~.",
  "This is *italic* and _under_.",
  "Use `code` and **`bold code`**.",
  "[link text](https://example.com/path) and ![picture](image.png)",
  "Visit https://example.com/a?b=1 now",
  "<b>html</b> tag",
  "```\nconst x = 1;\n```",
  "~~~\nsecret\n~~~",
  "| a | b |\n| - | - |\n| 1 | 2 |",
  "# Heading\n## Second\n- item one\n* item two\n1. numbered\n2) next\n> quoted",
  "- [x] done\n- [ ] open\n• bullet",
  "Hi @user and mail@example.com",
  "Note:\nEnd; here",
  "First line\nSecond line",
  "日本語の文。次",
  "Emoji 😀 done!",
  "Line with trailing spaces   ",
  "2 * 3 * 4",
  "a_b_c and foo_bar",
  "Mixed **bold**, *italic*, `code`, [link](x), https://y.z",
  "***both***",
  "Prefix > quote > nested",
];
for (const markdown of markdownCases) {
  push(ops("speechText", { text: markdown }), speechTextFromMarkdown(markdown));
}

const shortText = "Hello **world**";
const shortPlan = ops("speechPlan", { text: shortText });
push(shortPlan, { verbatim: true, speech: speechTextFromMarkdown(shortText), prompt: "" });
const longAnswer = "a".repeat(601);
const longPlan = ops("speechPlan", { text: longAnswer });
const expectedPrompt =
  "A voice says your reply aloud. The answer below is too long for the voice: reply with " +
  summaryRules +
  `Reply with the summary only.\n\nAnswer:\n${longAnswer}`;
push(longPlan, { verbatim: false, speech: "", prompt: expectedPrompt });
push(ops("summaryPrompt", { answer: longAnswer }), expectedPrompt);
push(ops("summaryFallback", { text: "" }), "The agent gave a long answer. It is in the chat.");
push(ops("summaryFallback", { text: "Summary" }), "Summary");

push(ops("toolResult", { success: true, text: "Hello **world**" }), {
  contentItems: [{ type: "inputText", text: speechTextFromMarkdown("Hello **world**") }],
  success: true,
});
push(ops("toolResult", { success: false, text: "Bad **x**" }), {
  contentItems: [{ type: "inputText", text: "Bad **x**" }],
  success: false,
});
push(ops("toolResult", { success: true, text: longAnswer }), {
  contentItems: [{ type: "inputText", text: `[long answer]\n${longAnswer}` }],
  success: true,
});
push(ops("toolResult", { success: true, text: "é".repeat(300) }), {
  contentItems: [{ type: "inputText", text: speechTextFromMarkdown("é".repeat(300)) }],
  success: true,
});
push(ops("toolResult", { success: true, text: "é".repeat(301) }), {
  contentItems: [{ type: "inputText", text: `[long answer]\n${"é".repeat(301)}` }],
  success: true,
});
push(ops("toolResult", { success: true, text: "" }), { contentItems: [{ type: "inputText", text: "" }], success: true });

push(ops("voiceNameNormalize", { name: '  Bob "the"   Builder  ' }), "Bob the Builder");
push(ops("voiceNameNormalize", { name: "Name\n\tWith   Space" }), "Name With Space");
push(ops("voiceNameClip", { name: `  ${"a".repeat(100)}` }), "a".repeat(78));
push(ops("voiceNameClip", { name: `${"b".repeat(79)}   ` }), "b".repeat(79));
push(ops("voiceNameClip", { name: "😀".repeat(50) }), "😀".repeat(40));

push(ops("startFailureText", { fullReason: "a".repeat(1100) }), {
  logReason: "a".repeat(1000),
  reason: "a".repeat(160),
});
push(ops("startFailureText", { fullReason: "😀".repeat(200) }), {
  logReason: "😀".repeat(200),
  reason: "😀".repeat(160),
});

push(ops("reasonAction", { message: null, otherAccounts: false }), {
  key: "error.voice.live.disconnected",
  logMessage: null,
  logKind: null,
  failure: false,
});
push(ops("reasonAction", { message: "", otherAccounts: true }), {
  key: "error.voice.live.disconnected",
  logMessage: null,
  logKind: null,
  failure: false,
});
push(ops("reasonAction", { message: "status 401 Unauthorized", otherAccounts: false }), {
  key: "error.voice.live.signIn",
  logMessage: null,
  logKind: null,
  failure: false,
});
push(ops("reasonAction", { message: "status 401 Unauthorized", otherAccounts: true }), {
  key: "error.voice.live.chooseAccount",
  logMessage: null,
  logKind: null,
  failure: false,
});
push(ops("reasonAction", { message: "status 404 POST /realtime/calls failed", otherAccounts: false }), {
  key: "error.voice.live.unavailable",
  logMessage: "OpenAI refused the live voice call.",
  logKind: "refused",
  failure: false,
});
push(ops("reasonAction", { message: "realtime websocket status 403 Forbidden", otherAccounts: false }), {
  key: "error.voice.live.refused",
  logMessage: "OpenAI refused the live voice call.",
  logKind: "refused",
  failure: false,
});
push(ops("reasonAction", { message: "stream disconnected before completion: error", otherAccounts: false }), {
  key: "error.voice.live.connectionLost",
  logMessage: "Live voice lost its connection to OpenAI.",
  logKind: "connectionLost",
  failure: false,
});
push(ops("reasonAction", { message: "content_filter stream disconnected before completion", otherAccounts: false }), {
  key: "error.voice.live.failed",
  logMessage: null,
  logKind: null,
  failure: true,
});
push(ops("reasonAction", { message: "something else", otherAccounts: false }), {
  key: "error.voice.live.failed",
  logMessage: null,
  logKind: null,
  failure: true,
});

push(ops("plainAction", { message: "status 401 Unauthorized", otherAccounts: false }), {
  key: "error.voice.live.signIn",
  logMessage: null,
});
push(ops("plainAction", { message: "status 401 Unauthorized", otherAccounts: true }), {
  key: "error.voice.live.chooseAccount",
  logMessage: null,
});
push(ops("plainAction", { message: "status 404 POST /realtime/calls failed", otherAccounts: false }), {
  key: "error.voice.live.unavailable",
  logMessage: "OpenAI refused the live voice call.",
});
push(ops("plainAction", { message: "realtime websocket status 403 Forbidden", otherAccounts: false }), {
  key: "error.voice.live.refused",
  logMessage: "OpenAI refused the live voice call.",
});
push(ops("plainAction", { message: "something else", otherAccounts: false }), { key: null, logMessage: null });

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} live voice logic case(s) differ. See ${join(outDir, "report.json")}`);
}
