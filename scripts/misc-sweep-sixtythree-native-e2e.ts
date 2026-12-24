import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtythree-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "answers-handled",
  mailboxStoreOps.answersHandledNative({
    delivery: { messageId: "m2", turnId: "t2" },
    position: 1,
    deliveries: [
      { messageId: "m1", status: "completed", turnId: "t1" },
      { messageId: "m2", status: "completed", turnId: "t2" },
    ],
    messages: [
      { id: "m1", sender: { kind: "agent", agentId: "a1" }, replyToMessageId: "req1", expectsReply: false },
      { id: "m2", sender: { kind: "agent", agentId: "a1" }, replyToMessageId: "req1", expectsReply: false },
    ],
    failedNoteIds: [],
  }),
  { handled: true },
);
push(
  results,
  "side-thread-waits",
  mailboxStoreOps.sideThreadWaitsNative({
    agentId: "a2",
    message: { senderTaskId: "task1", sender: { kind: "agent", agentId: "a1" } },
    messages: [
      {
        id: "m1",
        senderTaskId: "task1",
        sender: { kind: "agent", agentId: "a1" },
        expectsReply: true,
      },
    ],
    deliveries: [{ messageId: "m1", recipientAgentId: "a2" }],
  }),
  { waits: true },
);
push(
  results,
  "own-reply-found",
  mailboxStoreOps.hasOwnReplyNative({
    hasTurn: true,
    turnId: "t1",
    previousTurnIds: [],
    replies: ["r1"],
    idempotencyEntries: [{ key: "k:t1:req1", messageId: "r1" }],
    autoPrefix: "auto-result:",
    failedPrefix: "failed-request:",
  }),
  { hasReply: true },
);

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
  throw new Error(`${report.failed} misc sweep sixtythree case(s) differ. See ${join(outDir, "report.json")}`);
}
