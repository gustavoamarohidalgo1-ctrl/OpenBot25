import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "database-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `databaseLogic.${op}`, ...fields }))),
  );
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean | null;
  readonly detail?: string;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

let available = true;
try {
  call<string>("attachmentDecisionError", { d: { k: "error.backend.attachBetween", v: 3 } });
} catch {
  available = false;
}

if (!available) {
  const report = {
    ok: false,
    status: "pending-native-bridge-build",
    total: 14,
    failed: 0,
    cases: [
      "attachmentDecisionError",
      "migrationSeedSpecials",
      "migrationExpectedRowsUpgrade",
      "migrationSortedRows",
      "migrationHealthProblems",
      "migrationReleasedCases",
      "migrationForeignKeyOrder",
      "migrationDeclarations",
      "migrationTableShapes",
      "migrationSeedPlan",
      "mailboxProjection",
      "providerHistory",
      "conversationPrepared",
      "conversationStreamingMeta",
    ].map((name) => ({ name, pass: null })),
    script: "scripts/database-logic-native-e2e.ts",
    reason:
      "database_logic.rs is not yet wired into native/target/release/libopenbot_backend_bridge; the coordinator wires lib.rs and builds after all agents finish.",
  };
  writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: false, status: report.status, total: report.total })}\n`);
  process.exit(0);
}

check("attachmentDecisionError", () => {
  const error = (d: DynamicRecord): string | null => call<string | null>("attachmentDecisionError", { d });
  assert.equal(error({ k: "error.backend.attachBetween", t: null, p: "limit", v: 4 }), "Attach between 1 and 4 files.");
  assert.equal(
    error({ k: "error.backend.attachmentNotFile", t: null, p: "path", v: "/tmp/a" }),
    "Attachment is not a file: /tmp/a",
  );
  assert.equal(
    error({ k: "error.attachment.emptyFile", t: null, p: "name", v: "a.txt" }),
    "a.txt is empty or OpenBot cannot read it. Save the file again, then attach it again.",
  );
  assert.equal(
    error({ k: "error.backend.attachmentCopyFailed", t: null, p: "name", v: "b.txt" }),
    "OpenBot could not copy b.txt.",
  );
  assert.equal(error({ k: null, t: "plain failure", p: null, v: null }), "plain failure");
  assert.equal(error({ k: null, t: null, p: null, v: null }), null);
});

check("migrationSeedSpecials", () => {
  const events = call<readonly DynamicRecord[]>("migrationSeedSpecials", { t: "orchestration_events" });
  assert.equal(events.length, 4);
  assert.equal(events[0]?.aggregate_type, "thread");
  assert.equal(events[3]?.aggregate_type, "mailbox");
  const proxies = call<readonly DynamicRecord[]>("migrationSeedSpecials", { t: "browser_proxies" });
  assert.equal(proxies.length, 2);
  assert.equal(proxies[1]?.kind, "computer");
  const defaults = call<readonly DynamicRecord[]>("migrationSeedSpecials", { t: "unknown_table" });
  assert.deepEqual(defaults, [{}, {}]);
});

check("migrationExpectedRowsUpgrade", () => {
  const tables = [
    [
      "projection_provider_sessions",
      {
        columns: ["id", "state", "updated_at"],
        rows: [
          { id: "s1", state: "active", updated_at: "old" },
          { id: "s2", state: "inactive", updated_at: "old" },
        ],
      },
    ],
    ["removed_table", { columns: ["id"], rows: [{ id: 1 }] }],
  ];
  const result = call<{
    readonly tables?: readonly (readonly [
      string,
      { readonly columns: readonly string[]; readonly rows: readonly DynamicRecord[] },
    ])[];
    readonly unchecked?: readonly string[];
    readonly dropped?: readonly string[];
    readonly error?: string;
  }>("migrationExpectedRowsUpgrade", { tables, from: 9, to: 10, appliedAt: "2026-11-01T09:00:00.000Z" });
  assert.equal(result.error, undefined);
  const entries = result.tables ?? [];
  const sessions = entries.find((entry) => entry[0] === "projection_provider_sessions");
  assert.ok(sessions);
  assert.equal(sessions[1].rows[0]?.state, "inactive");
  assert.equal(sessions[1].rows[0]?.updated_at, "2026-11-01T09:00:00.000Z");
  assert.equal(sessions[1].rows[1]?.updated_at, "old");
  assert.deepEqual(result.dropped, []);
  const atEight = call<{
    readonly tables?: readonly (readonly [
      string,
      { readonly columns: readonly string[]; readonly rows: readonly DynamicRecord[] },
    ])[];
    readonly unchecked?: readonly string[];
    readonly dropped?: readonly string[];
    readonly error?: string;
  }>("migrationExpectedRowsUpgrade", {
    tables: [tables[1]],
    from: 7,
    to: 8,
    appliedAt: "2026-11-01T09:00:00.000Z",
  });
  assert.ok(atEight.unchecked?.includes("projection_thread_activities"));
  const botError = call<{ readonly error?: string }>("migrationExpectedRowsUpgrade", {
    tables: [["projection_agents", { columns: ["agent_id"], rows: [{ agent_id: "bot-1" }] }]],
    from: 12,
    to: 13,
    appliedAt: "2026-11-01T09:00:00.000Z",
  });
  assert.equal(botError.error, "The harness does not model migration 13 for `bot-` agent ids.");
});

check("migrationSortedRows", () => {
  const rows = call<DynamicRecord>("migrationSortedRows", {
    tables: [
      [
        "t1",
        ["a", "b"],
        [
          { a: 2, b: { __blob: [1, 2] } },
          { a: 1, b: null },
        ],
      ],
      ["t2", ["a"], null],
      ["t3", ["a"], [{ a: 9 }]],
    ],
    unchecked: ["t3"],
  });
  assert.deepEqual(rows.t1, ["[1,null]", '[2,"blob:0102"]']);
  assert.deepEqual(rows.t2, ["<table is missing>"]);
  assert.equal(rows.t3, undefined);
});

check("migrationHealthProblems", () => {
  const problems = call<readonly string[]>("migrationHealthProblems", {
    integrity: [{ integrity_check: "ok" }, { integrity_check: "row 5 missing" }],
    foreignKeys: [{ table: "child", rowid: 7, parent: "parent" }],
    fts: [
      { name: "docs", error: null },
      { name: "notes", error: "corrupt" },
    ],
  });
  assert.deepEqual(problems, ["row 5 missing", "foreign key: child row 7 -> parent", "notes: corrupt"]);
});

check("migrationReleasedCases", () => {
  const computed = call<{ readonly error?: string; readonly cases?: readonly DynamicRecord[] }>(
    "migrationReleasedCases",
    {
      data: {
        releases: [
          {
            tag: "v1",
            newInstall: { migrations: [8, [0, 1]], objects: ["h1", "h2"] },
            upgraded: { migrations: [[0, 1]], objects: ["h3"] },
          },
        ],
        statements: { h1: "CREATE a", h2: "CREATE b", h3: "CREATE c" },
      },
    },
  );
  assert.deepEqual(computed.cases, [
    { name: "v1 new install (schema 8)", migrations: [8], statements: ["CREATE a", "CREATE b"] },
    { name: "v1 upgraded through every release (schema undefined)", migrations: [], statements: ["CREATE c"] },
  ]);
  const missing = call<{ readonly error?: string }>("migrationReleasedCases", {
    data: { releases: [{ tag: "v1", newInstall: { migrations: [8], objects: ["h1"] } }], statements: {} },
  });
  assert.equal(missing.error, "h1");
});

check("migrationForeignKeyOrder", () => {
  const order = call<readonly string[]>("migrationForeignKeyOrder", {
    tables: ["grandchild", "child", "parent"],
    parents: { grandchild: ["child"], child: ["parent"], parent: [] },
  });
  assert.deepEqual(order, ["parent", "child", "grandchild"]);
});

check("migrationDeclarations", () => {
  const declarations = call<readonly DynamicRecord[]>("migrationDeclarations", {
    rows: [
      { type: "table", name: "t", tbl_name: "t", sql: "CREATE TABLE t (a INTEGER)" },
      { type: "index", name: "i", tbl_name: "t", sql: "CREATE INDEX i ON t (a)" },
    ],
    tokens: [
      ["CREATE", "TABLE", "t"],
      ["CREATE", "INDEX", "i"],
    ],
  });
  assert.deepEqual(declarations, [
    { type: "table", name: "t", table: "t", sql: ["CREATE", "TABLE", "t"] },
    { type: "index", name: "i", table: "t", sql: ["CREATE", "INDEX", "i"] },
  ]);
});

check("migrationTableShapes", () => {
  const shapes = call<DynamicRecord>("migrationTableShapes", {
    tables: [
      {
        name: "t",
        columns: [{ name: "a", type: "INTEGER", notnull: 0, dflt_value: null, pk: 1 }],
        indexes: [
          { name: "z", unique: 0, origin: "c", partial: 0, xinfo: [] },
          { name: "a", unique: 1, origin: "c", partial: 0, xinfo: [{ name: "a", desc: 0, key: 1 }] },
        ],
        foreignKeys: [{ table: "p", from: "a", to: "id", on_update: "NO ACTION", on_delete: "NO ACTION" }],
      },
    ],
  });
  const table = shapes.t;
  assert.ok(isDynamicRecord(table));
  const indexes = table.indexes;
  assert.ok(Array.isArray(indexes));
  assert.equal(isDynamicRecord(indexes[0]) ? indexes[0].name : undefined, "a");
});

check("migrationSeedPlan", () => {
  const plan = call<{
    readonly columns: readonly string[];
    readonly count: number;
    readonly rows: readonly { readonly row: number; readonly values: readonly DynamicRecord[] }[];
  }>("migrationSeedPlan", {
    table: "demo",
    columns: [
      { name: "id", type: "integer", hidden: 0, notnull: 0, pk: 1 },
      { name: "name", type: "text", hidden: 0, notnull: 0, pk: 0 },
      { name: "blob", type: "blob", hidden: 0, notnull: 0, pk: 0 },
    ],
    constraints: null,
    foreignKeys: [],
    parents: {},
    specials: [{}, {}],
  });
  assert.deepEqual(plan.columns, ["id", "name", "blob"]);
  assert.equal(plan.count, 2);
  assert.equal(plan.rows.length, 24);
  assert.deepEqual(plan.rows[0], { row: 0, values: [1, null, null] });
  assert.equal(plan.rows[4]?.values[1], "name-0");
  const blob = plan.rows.find((entry) => entry.values[2] !== null)?.values[2];
  assert.ok(isDynamicRecord(blob) && Array.isArray(blob.__blob));
});

check("mailboxProjection", () => {
  const wire = call<DynamicRecord>("mailboxChangesWire", {
    changes: {
      messageIds: ["m1"],
      deliveryIds: [],
      draftIds: [],
      generatedAttachmentIds: [],
      reactionKeys: [],
      idempotencyUpserts: [["k", "v"]],
      idempotencyDeletes: [],
    },
    messageLookup: { m1: { id: "m1" } },
    deliveryLookup: null,
  });
  assert.deepEqual(wire.messageLookup, { m1: { id: "m1" } });
  const state = call<DynamicRecord>("mailboxState", {
    idempotency: [{ idempotency_key: "k", message_id: "m" }],
    messages: [{ message_json: JSON.stringify({ id: "m" }) }],
    deliveries: [{ delivery_json: JSON.stringify({ id: "d" }) }],
    drafts: [{ metadata_json: JSON.stringify({ id: "a" }) }],
    generated: [],
    paused: [{ agent_id: "agent-1" }],
    reactions: [
      {
        agent_id: "agent-1",
        message_id: "m",
        emoji: "👍",
        actor_kind: "agent",
        actor_agent_id: "agent-2",
        updated_at: "2026-11-01T09:00:00.000Z",
      },
    ],
  });
  assert.equal(state.version, 3);
  assert.deepEqual(state.idempotency, { k: "m" });
  assert.deepEqual(state.pausedAgentIds, ["agent-1"]);
  const statements = call<DynamicRecord>("mailboxStatements", {
    raw: JSON.stringify({
      olderEventsDelete: "a",
      messageUpsert: "b",
      messageDelete: "c",
      messageJson: "d",
      deliveryUpsert: "e",
      deliveryDelete: "f",
      queueUpsert: "g",
      queueStateDelete: "h",
      reactionUpsert: "i",
      reactionDelete: "j",
      attachmentUpsert: "k",
      attachmentDelete: "l",
      idempotencyUpsert: "m",
      idempotencyDelete: "n",
      outboxInsert: "o",
    }),
  });
  assert.equal(statements.outboxInsert, "o");
  const request = call<DynamicRecord>("mailboxProjectionRequest", {
    sequence: 4,
    state: { reactions: [], drafts: [], generatedAttachments: [], pausedAgentIds: [], idempotency: {} },
    messages: [{ id: "m1", createdAt: "now", attachments: [] }],
    deliveries: [{ id: "d1" }],
    generatedAt: "now",
    changes: {
      messageIds: ["m1"],
      deliveryIds: ["d1"],
      draftIds: [],
      generatedAttachmentIds: [],
      reactionKeys: ["r"],
      idempotencyUpserts: [],
      idempotencyDeletes: ["k"],
    },
    attached: [["m1", ["a1"]]],
    stored: null,
  });
  assert.equal(request.op, "mailboxProjection");
  assert.deepEqual(request.deliveries, ["d1"]);
  assert.deepEqual(request.changes, {
    messages: [["m1", ["a1"]]],
    deliveries: ["d1"],
    drafts: [],
    generated: [],
    reactions: ["r"],
    idempotency: ["k"],
  });
  const steps = call<readonly DynamicRecord[]>("mailboxProjectionSteps", {
    steps: [
      ["messageUpsert", 0],
      ["deliveryUpsert", 1],
      ["queueUpsert", "agent-1", 1, "{}", 5],
    ],
  });
  assert.deepEqual(steps, [
    { k: 0, i: 0 },
    { k: 1, i: 1 },
    { k: 2, n: "queueUpsert", a: ["agent-1", 1, "{}", 5] },
  ]);
});

check("providerHistory", () => {
  assert.equal(call<string | null>("providerHistoryCursorJson", { previous: null, hasCursor: false }), null);
  assert.equal(call<string>("providerHistoryCursorJson", { previous: { a: 1 }, hasCursor: false }), '{"a":1}');
  assert.equal(
    call<string>("providerHistoryCompactedItemJson", { itemJson: "{}" }),
    '"sha256:44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"',
  );
  const row = call<DynamicRecord>("providerHistoryImportRow", {
    base: { sessionId: "s", threadId: "t", provider: "codex", externalSessionId: "e" },
    cursorJson: '{"x":1}',
    state: "active",
    created: { createdAt: "c", updatedAt: "u" },
  });
  assert.deepEqual(row, {
    sessionId: "s",
    threadId: "t",
    provider: "codex",
    externalSessionId: "e",
    cursor: { x: 1 },
    state: "active",
    createdAt: "c",
    updatedAt: "u",
  });
  const invalid = call<{ readonly error?: string }>("providerHistoryImportRow", {
    base: {},
    cursorJson: null,
    state: "bad",
    created: {},
  });
  assert.equal(invalid.error, "Invalid provider history import state: bad");
  const keys = call<readonly string[]>("providerHistoryStagingKeys", {
    fragment: {
      itemOffset: 3,
      items: [{ id: "a", kind: "userMessage" }, { kind: "assistantMessage" }],
    },
    maxIndex: 1,
  });
  assert.deepEqual(keys, ["a", "assistantMessage:4"]);
});

check("conversationPrepared", () => {
  const append = call<DynamicRecord>("conversationAppendMeta", {
    commandId: null,
    eventType: "response.delta",
    id: "uuid-1",
    now: "2026-11-01T09:00:00.000Z",
  });
  assert.deepEqual(append, { commandId: "conversation:response.delta:uuid-1", now: "2026-11-01T09:00:00.000Z" });
  const changes = call<DynamicRecord>("conversationPersistChangesMeta", {
    commandId: "fixed",
    eventType: "turn.started",
    id: "uuid-2",
    now: "now",
  });
  assert.deepEqual(changes, { commandId: "fixed", commandIdGenerated: false, now: "now" });
  const deleted = call<DynamicRecord>("conversationDeleteThreadPrepared", {
    id: "uuid-3",
    agentId: "a",
    threadId: "t",
    now: "now",
  });
  assert.equal(deleted.commandId, "conversation:conversation.history-deleted:uuid-3");
  const upsert = call<{ readonly prepared: DynamicRecord; readonly fallback: DynamicRecord }>(
    "conversationUpsertProviderPrepared",
    {
      input: {
        agentId: "a",
        threadId: "t",
        message: { id: "m" },
        eventType: null,
      },
      id: "uuid-4",
      now: "now",
    },
  );
  assert.equal(upsert.prepared.eventType, "provider-history.message-imported");
  assert.equal(upsert.prepared.commandId, "conversation:provider-history.message-imported:uuid-4");
  assert.equal(upsert.prepared.hasActiveTurnId, false);
  assert.equal(upsert.fallback.commandId, upsert.prepared.commandId);
});

check("conversationStreamingMeta", () => {
  const meta = call<DynamicRecord>("conversationUpsertProviderMeta", {
    eventType: "custom",
    commandId: "fixed",
    hasActiveTurnId: true,
    id: "uuid-5",
    now: "now",
  });
  assert.deepEqual(meta, { eventType: "custom", commandId: "fixed", hasActiveTurnId: true, now: "now" });
});

const failed = results.filter((entry) => !entry.pass);
const report = {
  ok: failed.length === 0,
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, total: report.total, failed: report.failed })}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} database logic case(s) differ. See ${join(out, "report.json")}`);
}
