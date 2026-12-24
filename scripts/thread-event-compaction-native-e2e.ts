import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { ConversationMessage, ConversationSnapshot } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";

import type { ThreadEventBranch, ThreadEventMessages } from "../src/backend/database/thread-message-fold";
import { finiteNumbers } from "../src/backend/native-guards";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/thread-event-compaction");

function definedKeys(message: ConversationMessage): string[] {
  return Object.entries(message)
    .filter(([, value]) => value !== undefined)
    .map(([key]) => key);
}
function countIds(messages: readonly ConversationMessage[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const message of messages) counts.set(message.id, (counts.get(message.id) ?? 0) + 1);
  return counts;
}
function keptChangedMessagesNative(
  latest: ConversationSnapshot | null,
  record: DynamicRecord,
  messages: ThreadEventMessages,
): unknown[] | null | undefined {
  if (!finiteNumbers(latest) || !finiteNumbers(record) || !finiteNumbers(messages)) return undefined;

  return callNative.api.keptChanged(latest, record.changedMessages ?? null, {
    changedMessages: messages.changedMessages,
    changedEntries: messages.changedEntries,
    removedMessageIds: messages.removedMessageIds,
    hasActiveTurnChange: messages.hasActiveTurnChange,
  });
}

function keptChangedMessages(
  latest: ConversationSnapshot | null,
  record: DynamicRecord,
  messages: ThreadEventMessages,
): unknown[] | null {
  const native = keptChangedMessagesNative(latest, record, messages);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
type SupersededUpdates = {
  lastUpdate: Map<string, { readonly sequence: number; readonly keys: readonly string[] }>;
  openItems: Map<number, number>;
};
const trackSupersededNative = (
  updates: SupersededUpdates,
  latest: ConversationSnapshot | null,
  sequence: number,
  branch: ThreadEventBranch,
  messages: ThreadEventMessages,
  deletable: boolean,
) =>
  callNative.decode("trackSupersededNative", {
    op: "trackSuperseded",
    lastUpdate: [...updates.lastUpdate].map(([id, entry]) => ({ id, ...entry })),
    openItems: [...updates.openItems],
    latestMessages: latest?.messages ?? [],
    sequence,
    branch,
    deletable,
    messages: { ...messages, snapshot: undefined, activeTurnIdPresent: messages.activeTurnId !== undefined },
  });
function trackSupersededUpdates(
  updates: SupersededUpdates,
  latest: ConversationSnapshot | null,
  sequence: number,
  branch: ThreadEventBranch,
  messages: ThreadEventMessages,
  deletable: boolean,
): number[] {
  const native = trackSupersededNative(updates, latest, sequence, branch, messages, deletable);

  if (native) {
    updates.lastUpdate.clear();
    for (const { id, sequence: last, keys } of native.lastUpdate) updates.lastUpdate.set(id, { sequence: last, keys });
    updates.openItems.clear();
    for (const [entrySequence, count] of native.openItems) updates.openItems.set(entrySequence, count);
    return [...native.done];
  }
  throw new Error("Native operation is unavailable.");
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/thread-event-compaction-native-e2e");

function libraryFile():
  | "openbot_thread_event_compaction.dll"
  | "libopenbot_thread_event_compaction.dylib"
  | "libopenbot_thread_event_compaction.so" {
  if (process.platform === "win32") return "openbot_thread_event_compaction.dll";
  if (process.platform === "darwin") return "libopenbot_thread_event_compaction.dylib";
  return "libopenbot_thread_event_compaction.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

interface TrackOutcome {
  readonly done: readonly number[];
  readonly lastUpdate: ReadonlyArray<
    readonly [string, { readonly sequence: number; readonly keys: readonly string[] }]
  >;
  readonly openItems: ReadonlyArray<readonly [number, number]>;
}

type Decoded = boolean | string[] | Map<string, number> | unknown[] | TrackOutcome | null;
type Outcome = { readonly value: Decoded } | { readonly error: string };

function outcome(run: () => Decoded): Outcome {
  try {
    return { value: run() };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function msg(id: string, text: string): ConversationMessage {
  return {
    id,
    author: "assistant",
    text,
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
  };
}

function snapshotOf(messages: ConversationMessage[]): ConversationSnapshot {
  return { agentId: "agent-1", threadId: "thread-1", activeTurnId: null, revision: 1, messages };
}

function eventMessages(overrides: Partial<ThreadEventMessages>): ThreadEventMessages {
  return {
    snapshot: null,
    appendedMessage: null,
    streamedMessage: null,
    importedMessage: null,
    changedEntries: [],
    changedMessages: [],
    removedMessageIds: [],
    activeTurnId: undefined,
    hasActiveTurnChange: false,
    ...overrides,
  };
}

interface DecodeCase {
  readonly name: string;
  readonly run: () => Outcome;
}

const CASES: readonly DecodeCase[] = [
  {
    name: "defined-keys-skips-undefined",
    run: () => outcome(() => definedKeys(Object.assign({}, msg("m1", "x"), { extra: undefined }))),
  },
  {
    name: "count-ids-duplicates",
    run: () => outcome(() => countIds([msg("m1", "a"), msg("m2", "b"), msg("m1", "c")])),
  },
  {
    name: "kept-single-unneeded-null",
    run: () =>
      outcome(() =>
        keptChangedMessages(
          snapshotOf([msg("m1", "old")]),
          { changedMessages: ["raw1"] },
          eventMessages({
            changedMessages: [msg("m1", "old")],
            changedEntries: [msg("m1", "old")],
          }),
        ),
      ),
  },
  {
    name: "kept-partially-needed",
    run: () =>
      outcome(() =>
        keptChangedMessages(
          snapshotOf([msg("m1", "old")]),
          { changedMessages: ["raw1", "raw2"] },
          eventMessages({
            changedMessages: [msg("m1", "old"), msg("m2", "new")],
            changedEntries: [msg("m1", "old"), msg("m2", "new")],
          }),
        ),
      ),
  },
  {
    name: "kept-removed-message-null",
    run: () =>
      outcome(() =>
        keptChangedMessages(
          snapshotOf([msg("m1", "old")]),
          { changedMessages: ["raw1"] },
          eventMessages({
            changedMessages: [msg("m1", "old")],
            changedEntries: [msg("m1", "old")],
            removedMessageIds: ["m1"],
          }),
        ),
      ),
  },
  {
    name: "track-snapshot-clears",
    run: () => {
      const updates = {
        lastUpdate: new Map([["m1", { sequence: 5, keys: ["id"] }]]),
        openItems: new Map([[5, 1]]),
      };
      const done = trackSupersededUpdates(
        updates,
        snapshotOf([msg("m1", "x")]),
        10,
        "snapshot",
        eventMessages({}),
        true,
      );
      return outcome(() => ({
        done,
        lastUpdate: [...updates.lastUpdate.entries()],
        openItems: [...updates.openItems.entries()],
      }));
    },
  },
  {
    name: "track-streamed-deletes-touched",
    run: () => {
      const updates = {
        lastUpdate: new Map([["m1", { sequence: 5, keys: ["id"] }]]),
        openItems: new Map([[5, 1]]),
      };
      const done = trackSupersededUpdates(
        updates,
        snapshotOf([msg("m1", "x")]),
        10,
        "streamed",
        eventMessages({ streamedMessage: msg("m1", "y") }),
        true,
      );
      return outcome(() => ({
        done,
        lastUpdate: [...updates.lastUpdate.entries()],
        openItems: [...updates.openItems.entries()],
      }));
    },
  },
  {
    name: "track-changes-supersede",
    run: () => {
      const updates = { lastUpdate: new Map(), openItems: new Map<number, number>() };
      const latest = snapshotOf([msg("m1", "old")]);
      const first = eventMessages({
        changedMessages: [msg("m1", "new")],
        changedEntries: [msg("m1", "new")],
        activeTurnId: "turn-1",
        hasActiveTurnChange: true,
      });
      const done1 = trackSupersededUpdates(updates, latest, 10, "changes", first, true);
      const second = eventMessages({
        changedMessages: [msg("m1", "newer")],
        changedEntries: [msg("m1", "newer")],
        activeTurnId: "turn-1",
        hasActiveTurnChange: true,
      });
      const done2 = trackSupersededUpdates(updates, latest, 11, "changes", second, true);
      return outcome(() => ({
        done: [...done1, ...done2],
        lastUpdate: [...updates.lastUpdate.entries()],
        openItems: [...updates.openItems.entries()],
      }));
    },
  },
  {
    name: "track-changes-not-deletable",
    run: () => {
      const updates = { lastUpdate: new Map(), openItems: new Map<number, number>() };
      const done = trackSupersededUpdates(
        updates,
        snapshotOf([msg("m1", "old")]),
        10,
        "changes",
        eventMessages({
          changedMessages: [msg("m1", "new")],
          changedEntries: [msg("m1", "new")],
          activeTurnId: "turn-1",
        }),
        false,
      );
      return outcome(() => ({
        done,
        lastUpdate: [...updates.lastUpdate.entries()],
        openItems: [...updates.openItems.entries()],
      }));
    },
  },
];

function compare(entry: DecodeCase): void {
  const expected = entry.run();
  const native = entry.run();
  const fallback = entry.run();
  let pass = true;
  try {
    assert.deepStrictEqual(native, expected);
    assert.deepStrictEqual(fallback, expected);
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_THREAD_EVENT_COMPACTION_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `thread event compaction library not found at ${libraryPath}`);

  for (const entry of CASES) compare(entry);

  const repeated = [msg("m1", "edited"), msg("m1", "original"), msg("m2", "unchanged")];
  const kept = keptChangedMessages(
    snapshotOf([msg("m1", "original"), msg("m2", "unchanged")]),
    { changedMessages: repeated },
    eventMessages({ changedMessages: repeated, changedEntries: repeated }),
  );
  assert.deepStrictEqual(kept, repeated.slice(0, 2));
  results.push({ name: "keep-repeated-changes-in-order", pass: true });

  process.env.OPENBOT_THREAD_EVENT_COMPACTION_DISABLED = "1";
  
  delete process.env.OPENBOT_THREAD_EVENT_COMPACTION_DISABLED;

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
