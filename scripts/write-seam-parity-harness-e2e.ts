import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { AgentSummary, ConversationMessage } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { databaseRows } from "../src/backend/database/database-rows";
import { withTransaction } from "../src/backend/database/sqlite-transaction";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { mailboxRows, saveMailboxRows } from "./mailbox-rows";

const OUT = resolve(import.meta.dirname, "../.openbot-build/write-seam-parity-harness-e2e");
mkdirSync(OUT, { recursive: true });

const EXCLUDED_COLUMNS = new Set(["event_id", "activity_id", "applied_at", "accepted_at", "occurred_at"]);
const FTS_SHADOW_SUFFIXES = ["_data", "_idx", "_content", "_docsize", "_config"];

type DumpValue = string | number | boolean | null | DumpValue[] | { [key: string]: DumpValue };

type DatabaseDump = {
  schema: [string, string][];
  sequences: DumpValue[][];
  tables: { [table: string]: { [column: string]: DumpValue }[] };
};

function isDumpValue(value: unknown): value is DumpValue {
  if (value === null || typeof value === "string" || typeof value === "number" || typeof value === "boolean") {
    return true;
  }
  if (Array.isArray(value)) return value.every((entry) => isDumpValue(entry));
  return isDynamicRecord(value) && Object.values(value).every((entry) => isDumpValue(entry));
}

function toDumpValue(value: unknown): DumpValue {
  const text = JSON.stringify(value) ?? "null";
  const parsed = JSON.parse(text);
  if (!isDumpValue(parsed)) throw new Error("Step returned a non-JSON value.");
  return parsed;
}

function normalizeJson(value: DumpValue): DumpValue {
  if (Array.isArray(value)) return value.map((entry) => normalizeJson(entry));
  if (typeof value === "object" && value !== null) {
    const out: { [key: string]: DumpValue } = {};
    for (const key of Object.keys(value).sort()) {
      const entry = value[key];
      if (entry !== undefined) out[key] = normalizeJson(entry);
    }
    return out;
  }
  return value;
}

function stable(value: DumpValue): string {
  return JSON.stringify(normalizeJson(value));
}

function parseDumpJson(text: string): DumpValue | null {
  try {
    const parsed = JSON.parse(text);
    return isDumpValue(parsed) ? normalizeJson(parsed) : null;
  } catch {
    return null;
  }
}

function normalizeCell(column: string, value: unknown): DumpValue {
  if (EXCLUDED_COLUMNS.has(column) || column.endsWith("_at")) return "<excluded>";
  if (column === "command_id" && typeof value === "string")
    return value.replace(/^(conversation|mailbox):.*$/, "$1:<random>");
  if (value instanceof Uint8Array) return { blobHex: Buffer.from(value).toString("hex") };
  if (typeof value === "bigint") return `bigint:${value.toString()}`;
  if (typeof value === "string" && (value.startsWith("{") || value.startsWith("["))) {
    return parseDumpJson(value) ?? value;
  }
  if (value === null || typeof value === "string" || typeof value === "number" || typeof value === "boolean") {
    return value;
  }
  return String(value);
}

function dump(database: OpenBotDatabase): DatabaseDump {
  const db = database.connection;
  const tableRows = databaseRows(
    db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name").all(),
  );
  const tables: { [table: string]: { [column: string]: DumpValue }[] } = {};
  for (const tableRow of tableRows) {
    const name = String(tableRow.name);
    if (name !== "thread_message_search" && FTS_SHADOW_SUFFIXES.some((suffix) => name.endsWith(suffix))) continue;
    const rows = databaseRows(db.prepare(`SELECT * FROM "${name}"`).all()).map((row) => {
      const out: { [column: string]: DumpValue } = {};
      for (const column of Object.keys(row)) out[column] = normalizeCell(column, row[column]);
      return out;
    });
    rows.sort((a, b) => stable(a).localeCompare(stable(b)));
    tables[name] = rows;
  }
  const schema = databaseRows(
    db.prepare("SELECT name, sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name").all(),
  ).map((row): [string, string] => [String(row.name), String(row.sql).replace(/\s+/g, " ").trim()]);
  const sequences = databaseRows(db.prepare("SELECT name, seq FROM sqlite_sequence ORDER BY name").all()).map((row) => [
    String(row.name),
    normalizeCell("seq", row.seq),
  ]);
  return { schema, sequences, tables };
}

function digest(value: DumpValue): string {
  return createHash("sha256").update(stable(value)).digest("hex");
}

function chief(): AgentSummary {
  return {
    id: "chief",
    provider: "codex",
    name: "Chief",
    title: "Coordinator",
    description: "",
    notifications: true,
    model: "gpt-5.6-luna",
    reasoningEffort: "medium",
    threadId: "openbot-thread-chief",
    workspacePath: "/tmp/openbot-chief",
    preview: "42",
    updatedAt: "2026-08-18T10:00:01.000Z",
    avatarSeed: "chief",
    avatarHue: null,
    avatarUrl: null,
  };
}

function second(): AgentSummary {
  return {
    ...chief(),
    id: "second",
    name: "Second",
    title: "Worker",
    threadId: "openbot-thread-second",
    workspacePath: "/tmp/openbot-second",
    preview: "7",
    avatarSeed: "second",
  };
}

function userMessage(id: string, text: string, createdAt: string): ConversationMessage {
  return { id, author: "user", text, createdAt, status: "completed" };
}

function assistantMessage(id: string, text: string, createdAt: string): ConversationMessage {
  return { id, turnId: "turn-1", author: "assistant", text, createdAt, status: "completed" };
}

async function createDatabase(): Promise<OpenBotDatabase> {
  const root = await mkdtemp(join(tmpdir(), "openbot-write-seam-"));
  const database = new OpenBotDatabase(root);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  return database;
}

const databaseA = await createDatabase();
const databaseB = await createDatabase();
const roots = { a: databaseA.userDataPath, b: databaseB.userDataPath };
const stepReports: { name: string; hash: string; tables: number }[] = [];

function compareStep(name: string, run: (database: OpenBotDatabase) => unknown): void {
  const resultA = run(databaseA);
  const resultB = run(databaseB);
  assert.equal(stable(toDumpValue(resultA)), stable(toDumpValue(resultB)), `step ${name} return values differ`);
  const dumpA = dump(databaseA);
  const dumpB = dump(databaseB);
  for (const table of Object.keys(dumpA.tables)) {
    const rowsA = dumpA.tables[table] ?? [];
    const rowsB = dumpB.tables[table] ?? [];
    assert.equal(rowsA.length, rowsB.length, `step ${name} table ${table} row count differs`);
    for (let index = 0; index < rowsA.length; index += 1) {
      const rowA = rowsA[index];
      const rowB = rowsB[index];
      assert.ok(rowA && rowB);
      assert.equal(
        stable(rowA),
        stable(rowB),
        `step ${name} table ${table} row ${index} differs: A=${stable(rowA)} B=${stable(rowB)}`,
      );
    }
  }
  assert.equal(stable(dumpA.schema), stable(dumpB.schema), `step ${name} schema differs`);
  assert.equal(stable(dumpA.sequences), stable(dumpB.sequences), `step ${name} sequences differ`);
  stepReports.push({ name, hash: digest(dumpA), tables: Object.keys(dumpA.tables).length });
}

compareStep("replace-agents", (database) =>
  database.replaceAgents("cmd-agents-1", [chief(), second()], "agents.imported"),
);
const afterAgentsHash = stepReports.at(-1)?.hash;
compareStep("replace-agents-retry", (database) =>
  database.replaceAgents("cmd-agents-1", [chief(), second()], "agents.imported"),
);
assert.equal(stepReports.at(-1)?.hash, afterAgentsHash, "receipt retry changed the dump");

compareStep("persist-conversation", (database) =>
  database.persistConversation(
    {
      agentId: "chief",
      threadId: "openbot-thread-chief",
      activeTurnId: null,
      revision: 0,
      messages: [
        userMessage("user-1", "Question one", "2026-08-20T10:00:00.000Z"),
        assistantMessage("assistant-1", "Answer one", "2026-08-20T10:00:01.000Z"),
      ],
    },
    "conversation.snapshot-updated",
    {},
    "cmd-conv-1",
  ),
);

compareStep("append-message", (database) =>
  database.appendConversationMessage({
    agentId: "chief",
    threadId: "openbot-thread-chief",
    activeTurnId: null,
    message: assistantMessage("assistant-2", "Answer two", "2026-08-20T10:00:02.000Z"),
    eventType: "response.completed",
    commandId: "cmd-append-1",
  }),
);

compareStep("persist-changes", (database) =>
  database.persistConversationChanges({
    agentId: "chief",
    threadId: "openbot-thread-chief",
    activeTurnId: null,
    changedMessages: [assistantMessage("assistant-1", "Answer one edited", "2026-08-20T10:00:01.000Z")],
    removedMessageIds: ["user-1"],
    eventType: "conversation.message-edited",
    commandId: "cmd-changes-1",
  }),
);

compareStep("mailbox-baseline", (database) =>
  saveMailboxRows(database, { commandId: "mailbox-baseline", eventType: "mailbox.baseline", rows: mailboxRows() }),
);

compareStep("persist-conv-and-mailbox", (database) =>
  withTransaction(database.connection, () => {
    saveMailboxRows(database, {
      eventType: "attachment.generated-batch",
      rows: mailboxRows({
        generatedAttachments: [
          {
            id: "generated-1",
            name: "screenshot.png",
            size: 12,
            kind: "image",
            mimeType: "image/png",
            previewKind: "image",
            previewUrl: "openbot-attachment://file/generated-1",
            path: "/tmp/screenshot.png",
            sha256: "hash",
          },
        ],
      }),
    });
    return database.persistConversation(
      {
        agentId: "chief",
        threadId: "openbot-thread-chief",
        activeTurnId: null,
        revision: 0,
        messages: [assistantMessage("assistant-3", "With attachment", "2026-08-20T10:00:03.000Z")],
      },
      "response.attachments-added",
      {},
    );
  }),
);

compareStep("streaming-message", (database) => {
  const snapshot = database.readConversation("chief", "openbot-thread-chief");
  const streamed = snapshot.messages.find((message) => message.id === "assistant-3");
  assert.ok(streamed);
  streamed.text = "Answer one streamed";
  return database.persistStreamingMessage({
    snapshot,
    messageId: streamed.id,
    eventType: "response.delta-flushed",
  });
});

compareStep("reserve-revisions", (database) => [
  database.reserveConversationRevision(),
  database.reserveConversationRevision(),
  database.reserveConversationRevision(),
]);
const afterReserveHash = stepReports.at(-1)?.hash;

compareStep("failed-dispatch", (database) => {
  try {
    database.dispatch(
      "cmd-fail-1",
      [
        {
          aggregateType: "agents",
          aggregateId: "agents",
          eventType: "agents.failed",
          payload: { agents: [] },
          occurredAt: "2026-08-20T10:00:04.000Z",
        },
      ],
      () => {
        throw new Error("boom");
      },
    );
    return "no-throw";
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
});
assert.equal(stepReports.at(-1)?.hash, afterReserveHash, "failed dispatch changed the dump");

compareStep("rebuild-projection", (database) => {
  const snapshot = database.rebuildThreadProjection("openbot-thread-chief");
  return {
    revision: snapshot.revision,
    messages: snapshot.messages.map((message) => message.id),
    commandResult: database.commandResult("cmd-fail-1") ?? null,
  };
});

const finalDumpA = dump(databaseA);
databaseA.close();
databaseB.close();

const reopenedA = new OpenBotDatabase(roots.a);
await Effect.runPromise(Effect.result(reopenedA.initialize()).pipe(Effect.asVoid));
const reopenedB = new OpenBotDatabase(roots.b);
await Effect.runPromise(Effect.result(reopenedB.initialize()).pipe(Effect.asVoid));
assert.equal(stable(dump(reopenedA)), stable(finalDumpA), "reopen changed dump A");
assert.equal(stable(dump(reopenedA)), stable(dump(reopenedB)), "reopened dumps differ");
const conversationA = reopenedA.readConversation("chief", "openbot-thread-chief");
const conversationB = reopenedB.readConversation("chief", "openbot-thread-chief");
assert.equal(stable(toDumpValue(conversationA)), stable(toDumpValue(conversationB)), "reopened conversations differ");
reopenedA.close();
reopenedB.close();

const raceRoot = await mkdtemp(join(tmpdir(), "openbot-write-seam-race-"));
const raceSeed = new OpenBotDatabase(raceRoot);
await Effect.runPromise(Effect.result(raceSeed.initialize()).pipe(Effect.asVoid));
raceSeed.close();

const reserveChildCode = `(async () => {
  const { OpenBotDatabase } = await import(${JSON.stringify(resolve(import.meta.dirname, "../src/backend/openbot-database.ts"))});
  const { Effect } = await import("effect");
  const database = new OpenBotDatabase(${JSON.stringify(raceRoot)});
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  const values = [];
  for (let index = 0; index < 300; index += 1) values.push(database.reserveConversationRevision());
  database.close();
  process.stdout.write(JSON.stringify(values));
})();`;

function runReserveChild(): Promise<number[]> {
  return new Promise((resolvePromise, rejectPromise) => {
    const child = spawn("bun", ["-e", reserveChildCode], { cwd: resolve(import.meta.dirname, "..") });
    let stdout = "";
    let stderr = "";
    child.stdout?.setEncoding("utf8");
    child.stderr?.setEncoding("utf8");
    child.stdout?.on("data", (chunk: string) => {
      stdout += chunk;
    });
    child.stderr?.on("data", (chunk: string) => {
      stderr += chunk;
    });
    child.once("error", rejectPromise);
    child.once("close", (code) => {
      if (code !== 0) {
        rejectPromise(new Error(`reserve child failed with code ${code}: ${stderr}`));
        return;
      }
      try {
        const parsed = JSON.parse(stdout);
        if (!Array.isArray(parsed) || !parsed.every((entry): entry is number => typeof entry === "number")) {
          throw new Error("reserve child wrote invalid values");
        }
        resolvePromise(parsed);
      } catch (cause) {
        rejectPromise(cause instanceof Error ? cause : new Error(String(cause)));
      }
    });
  });
}

const raceResults = await Promise.all([runReserveChild(), runReserveChild()]);
const allReserved = raceResults.flat();
for (const values of raceResults) {
  assert.equal(values.length, 300);
  for (let index = 1; index < values.length; index += 1) {
    assert.ok((values[index] ?? 0) > (values[index - 1] ?? 0), "reserved values must increase per process");
  }
}
assert.equal(new Set(allReserved).size, allReserved.length, "reserved values must be unique across processes");

const report = {
  passed: true,
  steps: stepReports,
  finalHash: stepReports.at(-1)?.hash ?? null,
  messages: conversationA.messages.map((message) => message.id),
  reserveRace: { processes: raceResults.length, perProcess: 300, unique: new Set(allReserved).size },
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
