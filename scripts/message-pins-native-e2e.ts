import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage, MessagePinner } from "@openbot/contracts/ipc";
import { nativeInlineAdapter } from "../src/backend/native-request";

const messagePins = nativeInlineAdapter("agent/message-pins", "openbot_native_message_pins_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "message-pins-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const canPinCases: Array<{ author: string; status: string; expected: boolean }> = [
  { author: "user", status: "completed", expected: true },
  { author: "assistant", status: "completed", expected: true },
  { author: "system", status: "completed", expected: false },
  { author: "user", status: "streaming", expected: false },
  { author: "system", status: "streaming", expected: false },
  { author: "user", status: "failed", expected: true },
];

for (const entry of canPinCases) {
  const native = messagePins.api.canPinNative(entry.author, entry.status);
  record(`can-pin:${entry.author}:${entry.status}`, native === entry.expected, native !== undefined);
}

interface DecisionInput {
  pinned: boolean;
  currentKind: "none" | "agent" | "person";
  pinnerKind: string;
  canPin: boolean;
  atLimit: boolean;
}

const decisionCases: Array<{ name: string; input: DecisionInput; expected: string }> = [
  {
    name: "unpin-no-current",
    input: { pinned: false, currentKind: "none", pinnerKind: "agent", canPin: false, atLimit: false },
    expected: "noop",
  },
  {
    name: "unpin-by-agent-on-person",
    input: { pinned: false, currentKind: "person", pinnerKind: "agent", canPin: false, atLimit: false },
    expected: "refusePerson",
  },
  {
    name: "unpin-by-person-on-agent",
    input: { pinned: false, currentKind: "agent", pinnerKind: "person", canPin: false, atLimit: false },
    expected: "unpin",
  },
  {
    name: "unpin-same-kind",
    input: { pinned: false, currentKind: "agent", pinnerKind: "agent", canPin: false, atLimit: false },
    expected: "unpin",
  },
  {
    name: "pin-not-pinnable",
    input: { pinned: true, currentKind: "none", pinnerKind: "agent", canPin: false, atLimit: false },
    expected: "refuseNotFound",
  },
  {
    name: "pin-already",
    input: { pinned: true, currentKind: "person", pinnerKind: "agent", canPin: true, atLimit: false },
    expected: "noop",
  },
  {
    name: "pin-at-limit",
    input: { pinned: true, currentKind: "none", pinnerKind: "agent", canPin: true, atLimit: true },
    expected: "refuseLimit",
  },
  {
    name: "pin-ok",
    input: { pinned: true, currentKind: "none", pinnerKind: "person", canPin: true, atLimit: false },
    expected: "pin",
  },
  {
    name: "pin-not-pinnable-beats-current",
    input: { pinned: true, currentKind: "agent", pinnerKind: "agent", canPin: false, atLimit: true },
    expected: "refuseNotFound",
  },
];

for (const entry of decisionCases) {
  const native = messagePins.select("text", { op: "writeDecision", ...entry.input }, "action");
  record(`decision:${entry.name}`, native === entry.expected, native !== undefined);
}

function messageOf(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
  return {
    id: "m1",
    author: "user",
    text: "hello",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

const attachment = {
  id: "att1",
  name: "notes.txt",
  size: 12,
  kind: "file" as const,
  mimeType: "text/plain",
  previewKind: "text" as const,
  previewUrl: null,
};

const pinnedCases: Array<{
  name: string;
  input: { message: ConversationMessage; pinnedAt: string; pinnedBy: MessagePinner; thread: unknown };
  expected: unknown;
}> = [
  {
    name: "user-person",
    input: {
      message: messageOf({ senderMember: { id: "u1", name: "Ann" } }),
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "person", sender: { id: "u1", name: "Ann" } },
      thread: { taskId: "task-1", title: "Big plans" },
    },
    expected: {
      messageId: "m1",
      taskId: "task-1",
      threadTitle: "Big plans",
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "person", sender: { id: "u1", name: "Ann" } },
      author: "user",
      sender: { id: "u1", name: "Ann" },
      senderAgentId: null,
      createdAt: "2026-01-01T00:00:00.000Z",
      text: "hello",
    },
  },
  {
    name: "agent-by-agent-no-thread",
    input: {
      message: messageOf({ author: "assistant", senderAgentId: "agent-9" }),
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "agent", agentId: "agent-9" },
      thread: null,
    },
    expected: {
      messageId: "m1",
      taskId: null,
      threadTitle: null,
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "agent", agentId: "agent-9" },
      author: "agent",
      sender: null,
      senderAgentId: "agent-9",
      createdAt: "2026-01-01T00:00:00.000Z",
      text: "hello",
    },
  },
  {
    name: "empty-text-attachments",
    input: {
      message: messageOf({ text: "   ", attachments: [attachment, { ...attachment, id: "att2", name: "photo.png" }] }),
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "person", sender: null },
      thread: null,
    },
    expected: {
      messageId: "m1",
      taskId: null,
      threadTitle: null,
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "person", sender: null },
      author: "user",
      sender: null,
      senderAgentId: null,
      createdAt: "2026-01-01T00:00:00.000Z",
      text: "notes.txt, photo.png",
    },
  },
  {
    name: "limits-slice",
    input: {
      message: messageOf({
        text: "x".repeat(1500),
        senderMember: { id: "u1", name: "N".repeat(200) },
      }),
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "person", sender: { id: "u2", name: "P".repeat(200) } },
      thread: { taskId: "task-1", title: "T".repeat(200) },
    },
    expected: {
      messageId: "m1",
      taskId: "task-1",
      threadTitle: "T".repeat(120),
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "person", sender: { id: "u2", name: "P".repeat(120) } },
      author: "user",
      sender: { id: "u1", name: "N".repeat(120) },
      senderAgentId: null,
      createdAt: "2026-01-01T00:00:00.000Z",
      text: "x".repeat(1000),
    },
  },
  {
    name: "agent-sender-member-ignored",
    input: {
      message: messageOf({
        author: "assistant",
        senderAgentId: "agent-9",
        senderMember: { id: "u1", name: "Ann" },
      }),
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "agent", agentId: "agent-9" },
      thread: null,
    },
    expected: {
      messageId: "m1",
      taskId: null,
      threadTitle: null,
      pinnedAt: "2026-01-02T00:00:00.000Z",
      pinnedBy: { kind: "agent", agentId: "agent-9" },
      author: "agent",
      sender: null,
      senderAgentId: "agent-9",
      createdAt: "2026-01-01T00:00:00.000Z",
      text: "hello",
    },
  },
];

for (const entry of pinnedCases) {
  const native = messagePins.select("records", { op: "listPins", pins: [entry.input] })?.[0];
  record(`pinned:${entry.name}`, same(native, entry.expected), native !== undefined);
}

const [unicode] =
  messagePins.select("records", {
    op: "listPins",
    pins: [
      {
        message: messageOf({ text: "café 😀" }),
        pinnedAt: "2026-01-02T00:00:00.000Z",
        pinnedBy: { kind: "agent", agentId: "a1" },
        thread: null,
      },
      {
        message: messageOf({ author: "system" }),
        pinnedAt: "2026-01-02T00:00:00.000Z",
        pinnedBy: { kind: "agent", agentId: "a1" },
        thread: null,
      },
    ],
  }) ?? [];
record("pinned:unicode", unicode?.text === "café 😀", unicode !== undefined);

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
  throw new Error(`${report.failed} message pin case(s) differ. See ${join(outDir, "report.json")}`);
}
