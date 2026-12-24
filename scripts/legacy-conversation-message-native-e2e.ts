import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { type ConversationMessage, isConversationMessage, isConversationTurnTrace } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { currentConversationMessage } from "../src/backend/database/legacy-conversation-message";
import { isJsonValue, type JsonValue } from "../src/backend/native-guards";
import { attemptNative, nativeLibrary } from "../src/backend/native-request";

const callNative = nativeLibrary("database/legacy-conversation-message");
function withoutInvalidTrace(value: JsonValue): JsonValue {
  if (!isDynamicRecord(value) || value.trace === undefined || isConversationTurnTrace(value.trace)) return value;
  const { trace: _dropped, ...message } = value;
  return message;
}

function legacyMessageCandidateNative(
  value: unknown,
  routineNameLimit: number,
): ConversationMessage | null | undefined {
  if (!Number.isInteger(routineNameLimit) || routineNameLimit < 0) return undefined;
  if (!isJsonValue(value, 0)) return undefined;
  const result = callNative({ op: "toCurrentMessage", value, routineNameLimit });
  if (result === undefined || !("value" in result)) return undefined;
  if (!isJsonValue(result.value, 0)) return undefined;
  const candidate = withoutInvalidTrace(result.value);
  return isConversationMessage(candidate) ? candidate : null;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "legacy-conversation-message-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

const base = {
  id: "msg-1",
  text: "hello",
  createdAt: "2026-01-01T00:00:00.000Z",
  author: "user",
  status: "completed",
};

const exchange = {
  direction: "incoming",
  messageId: "msg-0",
  senderAgentId: "agent-2",
  recipientAgentIds: ["agent-1"],
  replyToMessageId: "",
  deliveries: [],
};

const routine = (name: string) => ({
  routineId: "routine-1",
  runId: "run-1",
  name,
  scheduledFor: "2026-01-01T00:00:00.000Z",
});

const sender = { ...base, senderAgentId: "agent-1" };
const legacy = { ...base, senderBotId: "agent-1" };
const cases: Array<{ name: string; value: unknown; expected: unknown }> = [
  { name: "current-valid", value: base, expected: base },
  { name: "legacy-sender", value: legacy, expected: sender },
  {
    name: "legacy-all-keys",
    value: {
      ...base,
      author: "agent",
      senderBotId: "agent-9",
      botId: "bot-9",
      recipientBotId: "agent-2",
      recipientBotIds: ["agent-2", "agent-3"],
    },
    expected: {
      ...base,
      author: "agent",
      senderAgentId: "agent-9",
      agentId: "bot-9",
      recipientAgentId: "agent-2",
      recipientAgentIds: ["agent-2", "agent-3"],
    },
  },
  {
    name: "collision-current-wins",
    value: { ...base, senderBotId: "old-agent", senderAgentId: "new-agent" },
    expected: { ...base, senderAgentId: "new-agent" },
  },
  {
    name: "collision-current-first",
    value: { ...base, senderAgentId: "new-agent", senderBotId: "old-agent" },
    expected: { ...base, senderAgentId: "new-agent" },
  },
  { name: "kind-bot", value: { ...legacy, kind: "bot" }, expected: { ...sender, kind: "agent" } },
  {
    name: "kind-bot-nested",
    value: { ...legacy, nested: { kind: "bot", deep: [{ kind: "bot" }, { kind: "user" }] } },
    expected: { ...sender, nested: { kind: "agent", deep: [{ kind: "agent" }, { kind: "user" }] } },
  },
  {
    name: "deep-legacy-key",
    value: { ...legacy, deep: { senderBotId: "inner-agent" } },
    expected: { ...sender, deep: { senderAgentId: "inner-agent" } },
  },
  {
    name: "empty-reply-id",
    value: { ...legacy, replyToMessageId: "" },
    expected: { ...sender, replyToMessageId: null },
  },
  {
    name: "empty-exchange-reply-id",
    value: { ...legacy, exchange },
    expected: { ...sender, exchange: { ...exchange, replyToMessageId: null } },
  },
  {
    name: "routine-name-long",
    value: { ...legacy, routine: routine("x".repeat(100)) },
    expected: { ...sender, routine: routine("x".repeat(80)) },
  },
  {
    name: "routine-name-exact",
    value: { ...legacy, routine: routine("y".repeat(80)) },
    expected: { ...sender, routine: routine("y".repeat(80)) },
  },
  {
    name: "routine-name-invalid-result",
    value: { ...legacy, routine: { ...routine("ok"), name: 42 } },
    expected: null,
  },
  { name: "invalid-trace-dropped", value: { ...legacy, trace: { bogus: true } }, expected: sender },
  {
    name: "scalar-extra-keys",
    value: { ...legacy, count: 42, ratio: 1.5, flag: true, nothing: null },
    expected: { ...sender, count: 42, ratio: 1.5, flag: true, nothing: null },
  },
  { name: "missing-fields", value: { senderBotId: "agent-1" }, expected: null },
  { name: "string-value", value: "hello", expected: null },
  { name: "array-value", value: [legacy], expected: null },
  { name: "null-value", value: null, expected: null },
  {
    name: "unicode-legacy-message",
    value: { ...legacy, text: "Buenos días, café ☕", routine: routine(`${"á".repeat(79)}🍎`) },
    expected: { ...sender, text: "Buenos días, café ☕", routine: routine("á".repeat(79)) },
  },
  {
    name: "unicode-exact-limit",
    value: { ...legacy, routine: routine(`${"🍎".repeat(40)}ñ`) },
    expected: { ...sender, routine: routine("🍎".repeat(40)) },
  },
];

for (const { name, value, expected } of cases) {
  const actual = currentConversationMessage(value);
  const native = legacyMessageCandidateNative(value, 80);
  record(
    `message:${name}`,
    isDeepStrictEqual(actual, expected) && isDeepStrictEqual(native, expected),
    native !== undefined,
  );
}

record("message:absent", currentConversationMessage(undefined) === null, false);
for (const [name, extra] of Object.entries({ undefined, nan: Number.NaN })) {
  const invalid = { ...legacy, extra };
  assert.throws(() => currentConversationMessage(invalid), /Native operation is unavailable/);
  record(`message:${name}-value`, legacyMessageCandidateNative(invalid, 80) === undefined, false);
}

function routineNameNative(value: string, routineNameLimit: number): string | undefined {
  return attemptNative(
    () =>
      callNative.read<{ value: { routine: { name: string } } }>({
        op: "toCurrentMessage",
        value: { ...legacy, routine: routine(value) },
        routineNameLimit,
      }).value.routine.name,
  );
}

const nameCases = [
  { name: "short", value: "abc", limit: 80, expected: "abc" },
  { name: "exact", value: "y".repeat(80), limit: 80, expected: "y".repeat(80) },
  { name: "long", value: "x".repeat(100), limit: 80, expected: "x".repeat(80) },
  { name: "empty", value: "", limit: 80, expected: "" },
  { name: "small-limit", value: "abcdefghij", limit: 4, expected: "abcd" },
  { name: "multibyte", value: "niño", limit: 3, expected: "niñ" },
  { name: "emoji-crosses-limit", value: "a🍎", limit: 2, expected: "a" },
  { name: "empty-limit", value: "ñ", limit: 0, expected: "" },
];

for (const entry of nameCases) {
  const native = routineNameNative(entry.value, entry.limit);
  const stored = currentConversationMessage({ ...legacy, routine: routine(entry.value) });
  const pass = native === entry.expected && (entry.limit !== 80 || stored?.routine?.name === entry.expected);
  record(`routine-name:${entry.name}`, pass, native !== undefined);
}

const invalidLimits: Array<{ name: string; limit: number }> = [
  { name: "fraction", limit: 20.5 },
  { name: "negative", limit: -1 },
];

for (const entry of invalidLimits) {
  record(`invalid-limit:${entry.name}`, routineNameNative("abcdef", entry.limit) === undefined, false);
}

process.env.OPENBOT_LEGACY_MESSAGE_DISABLED = "1";
try {
  assert.throws(() => currentConversationMessage(legacy), /Native operation is unavailable/);
  record("disabled:legacy-message", legacyMessageCandidateNative(legacy, 80) === undefined, false);
} finally {
  delete process.env.OPENBOT_LEGACY_MESSAGE_DISABLED;
}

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
  throw new Error(`${report.failed} legacy message case(s) differ. See ${join(outDir, "report.json")}`);
}
