import assert from "node:assert/strict";
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { DatabaseSync } from "node:sqlite";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import {
  AGENT_DATABASE_METADATA_TABLE,
  type AgentDatabaseHostMessage,
  type AgentDatabaseHostProcess,
} from "../src/backend/agent-data/agent-database-protocol";
import { AgentDatabaseSupervisor } from "../src/backend/agent-data/agent-database-supervisor";
import { AgentTables, agentTableStatementDecision } from "../src/backend/agent-data/agent-tables";
import { bridgeValue } from "../src/backend/rust-backend";

const OUT = resolve(import.meta.dir, "../.openbot-build/agent-tables-flow-native-e2e");
const HOST = resolve(import.meta.dir, "../src/backend/agent-data/agent-database-host.ts");
mkdirSync(OUT, { recursive: true });

const children: ChildProcess[] = [];
const results: { name: string; pass: boolean }[] = [];

function record(name: string, condition: boolean): void {
  results.push({ name, pass: condition });
  assert.ok(condition, name);
}

type StepReply = { state: string; request: DynamicRecord | null; result: DynamicRecord | null };

function tableLogic<T>(op: string, fields: DynamicRecord): T {
  const reply: T = JSON.parse(JSON.stringify(bridgeValue({ op: `agentStoreLogic.${op}`, ...fields })));
  return reply;
}

function runTableFlow(input: DynamicRecord, replies: readonly (readonly unknown[])[]): DynamicRecord | null {
  let step = tableLogic<StepReply>("tfs", { ...input, db: "/db" });
  for (const rows of replies) {
    if (step.request === null) break;
    step = tableLogic<StepReply>("tfn", { s: step.state, o: { ok: true, value: { columns: [], rows, truncated: false } } });
  }
  return step.request === null ? step.result : null;
}

function stdioHost(): AgentDatabaseHostProcess {
  const child = spawn(
    process.platform === "win32" ? "node.exe" : "node",
    ["--import", "tsx", "--disable-warning=ExperimentalWarning", HOST],
    {
      stdio: ["pipe", "pipe", "inherit"],
    },
  );
  children.push(child);
  const listeners: ((message: AgentDatabaseHostMessage) => void)[] = [];
  createInterface({ input: child.stdout }).on("line", (line) => {
    const message: AgentDatabaseHostMessage = JSON.parse(line);
    for (const listener of listeners) listener(message);
  });
  return {
    send: (request) => child.stdin.write(`${JSON.stringify(request)}\n`),
    onMessage: (listener) => listeners.push(listener),
    onExit: (listener) => child.once("exit", (code) => listener(code)),
    kill: () => child.kill("SIGKILL"),
  };
}

let root = "";
let failure: string | null = null;
const opened: AgentTables[] = [];

try {
  const tableNames =
    "FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> 'openbot_metadata'";
  for (const { key, name = "", names = [], expected } of [
    { key: "schemaList", expected: `SELECT name, sql ${tableNames} ORDER BY name` },
    { key: "tableNames", expected: `SELECT name ${tableNames}` },
    { key: "owners", expected: "SELECT table_name, owner_agent_id FROM openbot_metadata" },
    {
      key: "metadataCreate",
      expected:
        "CREATE TABLE IF NOT EXISTS openbot_metadata (table_name TEXT PRIMARY KEY, owner_agent_id TEXT NOT NULL, created_at TEXT NOT NULL)",
    },
    {
      key: "forgetRemoved",
      expected:
        "DELETE FROM openbot_metadata WHERE table_name NOT IN (SELECT name FROM sqlite_master WHERE type = 'table')",
    },
    {
      key: "claimNew",
      expected: `INSERT OR IGNORE INTO openbot_metadata (table_name, owner_agent_id, created_at) SELECT name, ?, ? ${tableNames} AND name NOT IN (SELECT value FROM json_each(?))`,
    },
    { key: "dropTable", name: 'x"y', expected: 'DROP TABLE "x""y"' },
    {
      key: "rowCounts",
      names: ['a"b', "t2"],
      expected:
        'SELECT ? AS name, COUNT(*) AS row_count FROM "a""b" UNION ALL SELECT ? AS name, COUNT(*) AS row_count FROM "t2"',
    },
    { key: "unknown", expected: "" },
  ]) {
    record(`statement:${key}`, agentTableStatementDecision(key, name, names) === expected);
  }
  record("statement:quote", agentTableStatementDecision("dropTable", 'a"b') === 'DROP TABLE "a""b"');
  record("statement:quote-empty", agentTableStatementDecision("dropTable", "") === 'DROP TABLE ""');
  record("statement:quote-plain", agentTableStatementDecision("dropTable", "plain") === 'DROP TABLE "plain"');

  const rows = [
    ["t1", "CREATE TABLE t1"],
    ["t2", null],
  ];
  record(
    "summaries:native",
    isDeepStrictEqual(runTableFlow({ f: "list" }, [rows, [["t1", "agent1"]], [["t2", 3]]]), {
      ok: true,
      value: [
        { name: "t1", ownerAgentId: "agent1", rowCount: null, sql: "CREATE TABLE t1" },
        { name: "t2", ownerAgentId: null, rowCount: 3, sql: "" },
      ],
    }),
  );
  const removal = (name: string, replies: readonly (readonly unknown[])[]) =>
    runTableFlow({ f: "remove", a: "a", n: name }, replies);
  record(
    "find:index",
    isDeepStrictEqual(
      removal("t2", [
        [
          ["T1", "x"],
          ["T2", "x"],
        ],
        [["T2", "a"]],
        [],
        [],
        [],
      ]),
      { ok: true, value: "T2" },
    ),
  );
  record(
    "wanted",
    isDeepStrictEqual(removal("  Notes ", [[["notes", "x"]], [["notes", "a"]], [], [], []]), {
      ok: true,
      value: "notes",
    }),
  );
  record(
    "failure:no-table",
    isDeepStrictEqual(removal("notes", [[["T1", "x"]], [], []]), {
      ok: false,
      message: "There is no table called notes.",
    }),
  );
  record(
    "failure:owned",
    isDeepStrictEqual(removal("notes", [[["notes", "x"]], [["notes", "b"]], []]), {
      ok: false,
      message:
        "notes was created by another agent. Ask that agent to remove it, or the user can remove it in agent settings.",
    }),
  );
  record(
    "failure:too-many",
    isDeepStrictEqual(
      runTableFlow(
        {
          f: "execute",
          a: "a",
          q: "CREATE TABLE z(a)",
          p: [],
          change: "create",
          now: "2026-01-01T00:00:00.000Z",
          t: 64,
        },
        [Array.from({ length: 64 }, (_, index) => [`t${index}`])],
      ),
      {
        ok: false,
        message: "There are already 64 tables. Add columns or rows to a table that exists, or remove one you created.",
      },
    ),
  );
  record(
    "provision",
    isDeepStrictEqual(tableLogic<DynamicRecord>("tableProvision", { r: "/tmp/openbot-shared" }), {
      d: "/tmp/openbot-shared/Data",
      f: "/tmp/openbot-shared/Data/agent-data.db",
    }),
  );
  const { limits, ...statement } = tableLogic<DynamicRecord & { limits: DynamicRecord }>("tss", {
    db: "/tmp/openbot-shared/Data/agent-data.db",
    m: "write",
    p: true,
    t: ["p"],
    q: "SELECT 1",
    r: [1, "x", null],
  });
  record(
    "send-statement",
    isDeepStrictEqual(statement, {
      kind: "statement",
      databasePath: "/tmp/openbot-shared/Data/agent-data.db",
      mode: "write",
      provision: true,
      protectedTables: ["p"],
      sql: "SELECT 1",
      parameters: [1, "x", null],
    }) &&
      limits.maxRows === 500 &&
      limits.maxResultBytes === 256000 &&
      limits.maxCellChars === 2000 &&
      limits.maxPageCount === 65536 &&
      limits.busyTimeoutMs === 2000,
  );

  root = await mkdtemp(join(tmpdir(), "openbot-agent-tables-flow-e2e-"));
  const sharedRoot = join(root, "shared");
  const tables = new AgentTables({
    sharedRoot,
    supervisor: new AgentDatabaseSupervisor({ spawnHost: stdioHost }),
  });
  opened.push(tables);
  const bool = (value: boolean, name: string): void => record(name, value);
  const emptyListed = await Effect.runPromise(tables.list());
  bool(emptyListed.ok && emptyListed.value.length === 0, "flow:list-empty");
  const emptyShared = await Effect.runPromise(tables.listShared());
  bool(emptyShared.length === 0, "flow:list-shared-empty");
  const created = await Effect.runPromise(
    tables.execute("agent-a", "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL)", []),
  );
  bool(created.ok && typeof created.value.changes === "number", "flow:execute-create");
  const inserted = await Effect.runPromise(tables.execute("agent-a", "INSERT INTO notes (body) VALUES (?)", ["first"]));
  bool(inserted.ok && inserted.value.changes === 1 && inserted.value.lastInsertRowid === 1, "flow:execute-insert");
  const insertedTwo = await Effect.runPromise(
    tables.execute("agent-a", "INSERT INTO notes (body) VALUES (?)", ["second"]),
  );
  bool(
    insertedTwo.ok && insertedTwo.value.changes === 1 && insertedTwo.value.lastInsertRowid === 2,
    "flow:execute-insert-two",
  );
  const queried = await Effect.runPromise(tables.query("SELECT id, body FROM notes ORDER BY id", []));
  bool(
    queried.ok &&
      JSON.stringify(queried.value.columns) === JSON.stringify(["id", "body"]) &&
      JSON.stringify(queried.value.rows) ===
        JSON.stringify([
          [1, "first"],
          [2, "second"],
        ]) &&
      queried.value.truncated === false,
    "flow:query",
  );
  const listed = await Effect.runPromise(tables.list());
  bool(
    listed.ok &&
      listed.value.length === 1 &&
      listed.value[0]?.name === "notes" &&
      listed.value[0]?.ownerAgentId === "agent-a" &&
      listed.value[0]?.rowCount === 2 &&
      listed.value[0]?.sql === "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL)",
    "flow:list",
  );
  const shared = await Effect.runPromise(tables.listShared());
  bool(
    shared.length === 1 &&
      shared[0]?.name === "notes" &&
      shared[0]?.ownerAgentId === "agent-a" &&
      shared[0]?.rowCount === 2,
    "flow:list-shared",
  );
  const altered = await Effect.runPromise(tables.execute("agent-a", "ALTER TABLE notes ADD COLUMN extra TEXT", []));
  bool(altered.ok, "flow:execute-alter");
  const listedAfterAlter = await Effect.runPromise(tables.list());
  bool(
    listedAfterAlter.ok &&
      listedAfterAlter.value[0]?.ownerAgentId === "agent-a" &&
      listedAfterAlter.value[0]?.rowCount === 2,
    "flow:list-after-alter",
  );
  const oddCreated = await Effect.runPromise(tables.execute("agent-a", 'CREATE TABLE "odd""name" (id INTEGER)', []));
  bool(oddCreated.ok, "flow:create-odd-name");
  const removedOdd = await Effect.runPromise(tables.remove("agent-a", 'odd"name'));
  bool(removedOdd.ok && removedOdd.value === 'odd"name', "flow:remove-odd-name");
  const bCreated = await Effect.runPromise(tables.execute("agent-b", "CREATE TABLE b_table (id INTEGER)", []));
  bool(bCreated.ok, "flow:create-b");
  const droppedOther = await Effect.runPromise(tables.execute("agent-b", "DROP TABLE notes", []));
  bool(!droppedOther.ok && droppedOther.message.length > 0, "flow:protected-table");
  const listedAfterRefusal = await Effect.runPromise(tables.list());
  bool(
    listedAfterRefusal.ok && listedAfterRefusal.value.some((table) => table.name === "notes"),
    "flow:list-keeps-protected",
  );
  const ownedByOther = await Effect.runPromise(tables.remove("agent-b", "notes"));
  bool(
    !ownedByOther.ok &&
      ownedByOther.message ===
        "notes was created by another agent. Ask that agent to remove it, or the user can remove it in agent settings.",
    "flow:remove-owned-other",
  );
  const removedOwn = await Effect.runPromise(tables.remove("agent-b", "b_table"));
  bool(removedOwn.ok && removedOwn.value === "b_table", "flow:remove-own");
  await Effect.runPromise(tables.removeAsUser("notes"));
  const finalListed = await Effect.runPromise(tables.list());
  bool(finalListed.ok && finalListed.value.length === 0, "flow:removeAsUser");
  const missingRemove = await Effect.runPromise(tables.remove("agent-a", "missing"));
  bool(!missingRemove.ok && missingRemove.message === "There is no table called missing.", "flow:remove-missing");
  const missingExit = await Effect.runPromiseExit(tables.removeAsUser("missing"));
  bool(missingExit._tag === "Failure", "flow:removeAsUser-missing");
  await Effect.runPromise(tables.prewarm());
  record("flow:prewarm", true);

  const unicodeRoot = join(root, "unicode");
  mkdirSync(join(unicodeRoot, "Data"), { recursive: true });
  const seed = new DatabaseSync(join(unicodeRoot, "Data", "agent-data.db"));
  seed.exec(
    `CREATE TABLE ${AGENT_DATABASE_METADATA_TABLE} (table_name TEXT PRIMARY KEY, owner_agent_id TEXT NOT NULL, created_at TEXT NOT NULL)`,
  );
  seed.exec('CREATE TABLE "café" (id INTEGER PRIMARY KEY, label TEXT)');
  seed.exec("INSERT INTO \"café\" (label) VALUES ('naïve')");
  seed.exec(`INSERT INTO ${AGENT_DATABASE_METADATA_TABLE} VALUES ('café', 'agent-é', '2026-01-01T00:00:00.000Z')`);
  seed.close();
  const unicodeTables = new AgentTables({
    sharedRoot: unicodeRoot,
    supervisor: new AgentDatabaseSupervisor({ spawnHost: stdioHost }),
  });
  opened.push(unicodeTables);
  const unicodeListed = await Effect.runPromise(unicodeTables.list());
  bool(
    unicodeListed.ok &&
      unicodeListed.value.length === 1 &&
      unicodeListed.value[0]?.name === "café" &&
      unicodeListed.value[0]?.ownerAgentId === "agent-é" &&
      unicodeListed.value[0]?.rowCount === 1 &&
      unicodeListed.value[0]?.sql.includes('"café"'),
    "flow:unicode-list",
  );
  const unicodeRemoved = await Effect.runPromise(unicodeTables.remove("agent-é", "café"));
  bool(unicodeRemoved.ok && unicodeRemoved.value === "café", "flow:unicode-remove");
  const unicodeAfter = await Effect.runPromise(unicodeTables.list());
  bool(unicodeAfter.ok && unicodeAfter.value.length === 0, "flow:unicode-list-after");
} catch (error) {
  failure = error instanceof Error ? (error.stack ?? error.message) : String(error);
} finally {
  for (const tables of opened.splice(0)) tables.dispose();
  await Promise.all(
    children
      .splice(0)
      .filter((child) => child.exitCode === null && child.signalCode === null)
      .map((child) => new Promise((done) => child.once("exit", done))),
  );
  if (root !== "") await rm(root, { recursive: true, force: true });
}
const report = {
  passed: failure === null,
  total: results.length,
  failed: results.filter((entry) => !entry.pass).length,
  cases: results,
  failure,
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(
  `${JSON.stringify({ passed: report.passed, total: report.total, failed: report.failed, failure: report.failure }, null, 2)}\n`,
);
if (failure !== null) throw new Error("agent-tables-flow-native-e2e failed");
