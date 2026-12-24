import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { conversationKey, MemoryReviewCursors } from "../src/backend/agent/memory-review-cursors";
import type { Cursor as MemoryReviewCursor } from "../src/backend/agent/memory-review-cursors-types";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "memory-review-cursors-native-e2e");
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

record("key:null-thread", conversationKey("agent-1", null) === "agent-1", true);
record("key:thread", conversationKey("agent-1", "thread-9") === "agent-1\u0000thread-9", true);

const entries: MemoryReviewCursor[] = [
  { agentId: "agent-1", threadId: null, cursor: "c1" },
  { agentId: "agent-1", threadId: "t1", cursor: "c2" },
  { agentId: "agent-2", threadId: null, cursor: "c3" },
];

function cursorState(cursors: MemoryReviewCursor[]) {
  const created = bridgeValue({ op: "memoryReviewCursors.create" });
  if (!isDynamicRecord(created) || typeof created.instance !== "number") throw new Error("No cursor state.");
  const { instance } = created;
  const call = (op: string, input: DynamicRecord = {}) =>
    bridgeValue({ op: `memoryReviewCursors.${op}`, instance, ...input });
  call("replaceAll", { cursors: cursors.map((entry) => ({ ...entry })) });
  return call;
}

const getCases: Array<{ agentId: string; threadId: string | null; expected: string | null }> = [
  { agentId: "agent-1", threadId: null, expected: "c1" },
  { agentId: "agent-1", threadId: "t1", expected: "c2" },
  { agentId: "agent-1", threadId: "t2", expected: null },
  { agentId: "agent-2", threadId: null, expected: "c3" },
  { agentId: "agent-9", threadId: null, expected: null },
];

const stored = cursorState(entries);
for (const { agentId, threadId, expected } of getCases) {
  record(`get:${agentId}:${threadId ?? "null"}`, stored("get", { agentId, threadId }) === expected, true);
}

const setCases: Array<{
  name: string;
  agentId: string;
  threadId: string | null;
  cursor: string | null;
  expected: string;
}> = [
  { name: "noop-same", agentId: "agent-1", threadId: null, cursor: "c1", expected: "noop" },
  { name: "delete-existing", agentId: "agent-1", threadId: null, cursor: null, expected: "delete" },
  { name: "noop-missing-null", agentId: "agent-9", threadId: null, cursor: null, expected: "noop" },
  { name: "set-new", agentId: "agent-9", threadId: null, cursor: "c9", expected: "set" },
  { name: "set-change", agentId: "agent-1", threadId: "t1", cursor: "c2b", expected: "set" },
  { name: "set-thread-missing", agentId: "agent-1", threadId: "t2", cursor: "cx", expected: "set" },
];

for (const { name, agentId, threadId, cursor, expected } of setCases) {
  const state = cursorState(entries);
  const changed = state("set", { agentId, threadId, cursor });
  const others = entries.filter((entry) => entry.agentId !== agentId || entry.threadId !== threadId);
  record(
    `set:${name}`,
    changed === (expected !== "noop") &&
      state("get", { agentId, threadId }) === cursor &&
      others.every((entry) => state("get", { agentId: entry.agentId, threadId: entry.threadId }) === entry.cursor),
    true,
  );
}

const forgetOne = cursorState(entries);
record(
  "forget:agent-1",
  forgetOne("forgetAgent", { agentId: "agent-1" }) === true && same(forgetOne("values"), entries.slice(2)),
  true,
);
const forgetNone = cursorState(entries);
record(
  "forget:missing",
  forgetNone("forgetAgent", { agentId: "agent-9" }) === false && same(forgetNone("values"), entries),
  true,
);

record(
  "dedupe:order-and-last-value",
  same(
    cursorState([
      { agentId: "a1", threadId: null, cursor: "first" },
      { agentId: "a2", threadId: null, cursor: "other" },
      { agentId: "a1", threadId: null, cursor: "second" },
      { agentId: "a1", threadId: "t1", cursor: "thread" },
      { agentId: "a2", threadId: null, cursor: "other2" },
    ])("values"),
    [
      { agentId: "a1", threadId: null, cursor: "second" },
      { agentId: "a2", threadId: null, cursor: "other2" },
      { agentId: "a1", threadId: "t1", cursor: "thread" },
    ],
  ),
  true,
);

interface WiredOutcome {
  gets: Array<string | null>;
  afterDelete: string | null;
  afterForget: Array<string | null>;
  fileCursors: MemoryReviewCursor[];
}

async function wiredRun(): Promise<WiredOutcome> {
  const root = await mkdtemp(join(tmpdir(), "openbot-memory-review-cursors-"));
  const path = join(root, "cursors.json");
  const store = new MemoryReviewCursors(path);
  await Effect.runPromise(store.set("agent-1", null, "c1"));
  await Effect.runPromise(store.set("agent-1", "t1", "c2"));
  await Effect.runPromise(store.set("agent-2", null, "c3"));
  await Effect.runPromise(store.set("agent-1", null, "c1"));
  const gets = [
    store.get("agent-1", null),
    store.get("agent-1", "t1"),
    store.get("agent-2", null),
    store.get("agent-9", null),
  ];
  await Effect.runPromise(store.set("agent-1", null, null));
  const afterDelete = store.get("agent-1", null);
  await Effect.runPromise(store.forgetAgent("agent-9"));
  await Effect.runPromise(store.forgetAgent("agent-1"));
  const afterForget = [store.get("agent-1", "t1"), store.get("agent-2", null)];
  const parsed = JSON.parse(readFileSync(path, "utf8"));
  if (!isDynamicRecord(parsed) || !Array.isArray(parsed.cursors)) throw new Error("Stored cursors file is invalid.");
  const fileCursors: MemoryReviewCursor[] = [];
  for (const entry of parsed.cursors) {
    if (!isDynamicRecord(entry)) throw new Error("Stored cursor entry is invalid.");
    if (typeof entry.agentId !== "string" || typeof entry.cursor !== "string") {
      throw new Error("Stored cursor entry is invalid.");
    }
    if (entry.threadId !== null && typeof entry.threadId !== "string") {
      throw new Error("Stored cursor entry is invalid.");
    }
    fileCursors.push({ agentId: entry.agentId, threadId: entry.threadId, cursor: entry.cursor });
  }
  return { gets, afterDelete, afterForget, fileCursors };
}

const wiredActual = await wiredRun();
record(
  "wired:store-flow",
  same(wiredActual, {
      gets: ["c1", "c2", "c3", null],
      afterDelete: null,
      afterForget: [null, "c3"],
      fileCursors: [{ agentId: "agent-2", threadId: null, cursor: "c3" }],
    }),
  true,
);

record(
  "get:accented-text",
  cursorState([{ agentId: "agent-1", threadId: null, cursor: "café" }])("get", {
    agentId: "agent-1",
    threadId: null,
  }) === "café",
  true,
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
  throw new Error(`${report.failed} memory review cursor case(s) differ. See ${join(outDir, "report.json")}`);
}
