import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { feedbackSentItemType, feedbackWithdrawnItemType } from "@openbot/contracts/feedback";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { FeedbackWithdrawal } from "../src/backend/agent/feedback-withdrawal";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { feedbackCardTitleNative: feedbackCardTitle } = nativeInlineAdapter(
  "agent/feedback-withdrawal",
  "openbot_native_feedback_withdrawal_v1",
).required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "feedback-withdrawal-native-e2e");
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

const titleCases: Array<{ text: string; prefix: string; expected: string }> = [
  { text: "Report sent: Broken login", prefix: "Report sent: ", expected: "Broken login" },
  { text: "Report sent: café bug", prefix: "Report sent: ", expected: "café bug" },
  { text: "Other text", prefix: "Report sent: ", expected: "Other text" },
  { text: "Report sent: ", prefix: "Report sent: ", expected: "" },
  { text: "", prefix: "Report sent: ", expected: "" },
  { text: "Report sent", prefix: "Report sent: ", expected: "Report sent" },
];

for (const entry of titleCases) {
  const native = feedbackCardTitle(entry.text, entry.prefix);
  record(`title:${JSON.stringify(entry.text)}`, native === entry.expected, native !== undefined);
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

const ISSUE = 7;

const message = (id: string, itemType: string | undefined): ConversationMessage => ({
  id,
  author: "system",
  source: "system",
  text: "Report sent: Broken login",
  createdAt: "2026-01-01T00:00:00.000Z",
  status: "completed",
  itemType,
});

const reported = (ids: readonly string[], hits: readonly boolean[]) =>
  ids.map((id, index) => message(id, hits[index] ? feedbackSentItemType(ISSUE) : undefined));

function withdrawalOver(messages: ConversationMessage[], stored: ConversationMessage[]) {
  const persisted: ConversationMessage[] = [];
  const snapshot = { agentId: "agent", threadId: "thread", activeTurnId: null, revision: 0, messages };
  const database = {
    readConversationMessages: () => [],
    readConversationMessagesOfItemType: () => stored,
    readConversationPage: () => ({ activeTurnId: null }),
    persistConversationChangesAsync: ({ changedMessages }: { changedMessages: ConversationMessage[] }) =>
      Effect.sync(() => persisted.push(...changedMessages)),
  };
  const options = {
    store: { list: () => [{ id: "agent", threadId: "thread" }], database },
    conversation: { ensureSnapshot: () => snapshot, setSnapshot: () => {}, publishConversation: () => {} },
    tasks: { openTaskIds: () => [], threadId: () => null, read: () => snapshot, changed: () => {} },
    feedback: { withdraw: () => Effect.succeed({ status: "withdrawn" }) },
  };
  return { withdrawal: Reflect.construct(FeedbackWithdrawal, [options]) as FeedbackWithdrawal, persisted };
}

const cardCases = [
  { name: "no-target", messages: [], expected: "notFound", changed: 0 },
  { name: "no-issue", messages: [message("card", undefined)], expected: "notFound", changed: 0 },
  {
    name: "already-withdrawn",
    messages: [message("card", feedbackWithdrawnItemType(ISSUE))],
    expected: "withdrawn",
    changed: 0,
  },
  { name: "withdraw", messages: [message("card", feedbackSentItemType(ISSUE))], expected: "withdrawn", changed: 1 },
];

for (const entry of cardCases) {
  const { withdrawal, persisted } = withdrawalOver(entry.messages, []);
  const result = Effect.runSync(withdrawal.withdrawCard({ agentId: "agent", messageId: "card" }));
  record(`decision:${entry.name}`, result.status === entry.expected && persisted.length === entry.changed, true);
}

function changedIds(messages: ConversationMessage[], stored: ConversationMessage[], card?: ConversationMessage) {
  const { withdrawal, persisted } = withdrawalOver(messages, stored);
  Effect.runSync(withdrawal.withdraw("agent", "thread", ISSUE, card && { threadId: "thread", message: card }));
  return persisted.map((entry) => entry.id);
}

const snapshotCases: Array<{ hits: boolean[]; expected: number[] }> = [
  { hits: [], expected: [] },
  { hits: [false, false], expected: [] },
  { hits: [true, false, true], expected: [0, 2] },
  { hits: [true, true], expected: [0, 1] },
];

for (const entry of snapshotCases) {
  const ids = entry.hits.map((_hit, index) => `m${index}`);
  const changed = changedIds(reported(ids, entry.hits), []);
  record(`snapshot:${entry.hits.join(",")}`, same(changed, entry.expected.map((index) => ids[index])), true);
}

const storedCases: Array<{
  name: string;
  ids: string[];
  hits: boolean[];
  snapshotHitIds: string[];
  expected: number[];
}> = [
  {
    name: "all-hit",
    ids: ["a", "b", "c"],
    hits: [true, true, true],
    snapshotHitIds: [],
    expected: [0, 1, 2],
  },
  {
    name: "snapshot-skips",
    ids: ["a", "b", "c"],
    hits: [true, true, true],
    snapshotHitIds: ["b"],
    expected: [0, 2],
  },
  {
    name: "duplicate-ids-dedupe",
    ids: ["a", "b", "a", "c", "b"],
    hits: [true, true, true, false, true],
    snapshotHitIds: [],
    expected: [0, 1],
  },
  {
    name: "no-hits",
    ids: ["a", "b"],
    hits: [false, false],
    snapshotHitIds: [],
    expected: [],
  },
  {
    name: "card-first-then-stored-dup",
    ids: ["card", "stored-1", "card"],
    hits: [true, true, true],
    snapshotHitIds: ["stored-1"],
    expected: [0],
  },
];

for (const entry of storedCases) {
  const loaded = reported(
    entry.snapshotHitIds,
    entry.snapshotHitIds.map(() => true),
  );
  const candidates = reported(entry.ids, entry.hits);
  const [card, ...rest] = candidates;
  const changed = entry.name.startsWith("card-first")
    ? changedIds(loaded, rest, card)
    : changedIds(loaded, candidates);
  const expected = [...entry.snapshotHitIds, ...entry.expected.map((index) => entry.ids[index])];
  record(`stored:${entry.name}`, same(changed, expected), true);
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
  throw new Error(`${report.failed} feedback withdrawal case(s) differ. See ${join(outDir, "report.json")}`);
}
