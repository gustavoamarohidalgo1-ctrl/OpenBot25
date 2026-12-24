import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "agent-store-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, fields: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `agentStoreLogic.${op}`, ...fields }))),
  );
}

type CellValue = string | number | null | { readonly blobBytes: number };
type FlowStep = {
  readonly state: string;
  readonly request: DynamicRecord | null;
  readonly result: DynamicRecord | null;
};
type FailureResult = {
  readonly kind: string;
  readonly message: string;
  readonly sqliteCode?: number;
};

const checks: ReadonlyArray<{ readonly name: string; readonly run: () => void }> = [
  {
    name: "tableDecisions",
    run: () => {
      assert.equal(
        call<string>("tableStatement", { k: "schemaList", n: "", ns: [] }),
        "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> 'openbot_metadata' ORDER BY name",
      );
      assert.equal(call<string>("tableStatement", { k: "dropTable", n: 'x"y', ns: [] }), 'DROP TABLE "x""y"');
      assert.equal(
        call<string>("tableStatement", { k: "rowCounts", n: "", ns: ['a"b', "t2"] }),
        'SELECT ? AS name, COUNT(*) AS row_count FROM "a""b" UNION ALL SELECT ? AS name, COUNT(*) AS row_count FROM "t2"',
      );
      assert.equal(call<string>("tableStatement", { k: "unknown", n: "", ns: [] }), "");
      assert.deepEqual(
        call<DynamicRecord>("tableRowMap", {
          r: [
            ["t1", "agent1"],
            ["t2", ""],
          ],
          w: false,
        }),
        { t1: "agent1" },
      );
      assert.deepEqual(
        call<DynamicRecord>("tableRowMap", {
          r: [
            ["t1", "agent1"],
            ["t2", 3],
          ],
          w: true,
        }),
        {
          t2: 3,
        },
      );
      assert.equal(call<string>("tableFailure", { k: "noTable", n: "notes", l: 0 }), "There is no table called notes.");
      assert.equal(
        call<string>("tableFailure", { k: "ownedByOther", n: "notes", l: 0 }),
        "notes was created by another agent. Ask that agent to remove it, or the user can remove it in agent settings.",
      );
      assert.equal(
        call<string>("tableFailure", { k: "tooManyTables", n: "", l: 64 }),
        "There are already 64 tables. Add columns or rows to a table that exists, or remove one you created.",
      );
      assert.deepEqual(call<DynamicRecord>("tableProvision", { r: "/shared" }), {
        d: join("/shared", "Data"),
        f: join("/shared", "Data", "agent-data.db"),
      });
      const statement = call<DynamicRecord>("tss", {
        db: "/data/a.db",
        m: "read",
        p: false,
        t: ["x"],
        q: "SELECT 1",
        r: [1],
      });
      assert.equal(statement.kind, "statement");
      assert.equal(statement.databasePath, "/data/a.db");
      assert.equal(statement.mode, "read");
      assert.equal(statement.provision, false);
      assert.deepEqual(statement.protectedTables, ["x"]);
      assert.equal(statement.sql, "SELECT 1");
      assert.deepEqual(statement.parameters, [1]);
      assert.equal(isDynamicRecord(statement.limits), true);
      if (isDynamicRecord(statement.limits)) {
        assert.equal(statement.limits.maxSqlLength, 20_000);
        assert.equal(statement.limits.maxRows, 500);
        assert.equal(statement.limits.busyTimeoutMs, 2_000);
      }
    },
  },
  {
    name: "tableFlows",
    run: () => {
      const start = call<FlowStep>("tfs", { f: "list", db: "/data/a.db" });
      assert.equal(start.result, null);
      assert.ok(start.request !== null);
      if (start.request !== null) {
        assert.equal(start.request.kind, "statement");
        assert.equal(start.request.databasePath, "/data/a.db");
        assert.equal(start.request.mode, "read");
        assert.equal(start.request.provision, false);
        assert.deepEqual(start.request.protectedTables, []);
        assert.deepEqual(start.request.parameters, []);
        assert.equal(
          start.request.sql,
          "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> 'openbot_metadata' ORDER BY name",
        );
      }
      const parsedState = JSON.parse(start.state);
      if (!isDynamicRecord(parsedState)) throw new Error("Invalid flow state.");
      assert.equal(parsedState.flow, "list");
      assert.equal(parsedState.databasePath, "/data/a.db");
      assert.equal(parsedState.metadataTable, "openbot_metadata");
      assert.ok(isDynamicRecord(parsedState.limits));
      const done = call<FlowStep>("tfn", {
        s: start.state,
        o: { ok: true, value: { columns: ["name", "sql"], rows: [], truncated: false } },
      });
      assert.equal(done.request, null);
      assert.deepEqual(done.result, { ok: true, value: [] });
      const query = call<FlowStep>("tfs", { f: "query", db: "/data/a.db", q: "SELECT 1", p: [] });
      assert.equal(query.result, null);
      assert.ok(query.request !== null);
      if (query.request !== null) {
        assert.equal(query.request.sql, "SELECT 1");
        assert.equal(query.request.mode, "read");
      }
      const queried = call<FlowStep>("tfn", {
        s: query.state,
        o: { ok: true, value: { columns: ["x"], rows: [[1]], truncated: false } },
      });
      assert.equal(queried.request, null);
      assert.deepEqual(queried.result, {
        ok: true,
        value: { columns: ["x"], rows: [[1]], truncated: false },
      });
    },
  },
  {
    name: "databaseHostDecisions",
    run: () => {
      const constants: DynamicRecord = {
        SQLITE_OK: 0,
        SQLITE_DENY: 1,
        SQLITE_ATTACH: 2,
        SQLITE_DETACH: 3,
        SQLITE_PRAGMA: 4,
        SQLITE_CREATE_VTABLE: 5,
        SQLITE_FUNCTION: 6,
        SQLITE_INSERT: 7,
        SQLITE_UPDATE: 8,
        SQLITE_DELETE: 9,
        SQLITE_DROP_TABLE: 10,
        SQLITE_DROP_VTABLE: 11,
        SQLITE_ALTER_TABLE: 12,
        SQLITE_CREATE_TRIGGER: 13,
        SQLITE_DROP_TRIGGER: 14,
        SQLITE_DROP_TEMP_TRIGGER: 15,
        SQLITE_CREATE_TEMP_TRIGGER: 16,
      };
      const authorize = (fields: DynamicRecord): number =>
        call<number>("authorize", {
          a: 0,
          b: null,
          c: null,
          d: null,
          p: false,
          pt: [],
          m: "openbot_metadata",
          mp: ["data_version", "page_size"],
          av: [],
          df: [],
          k: constants,
          ...fields,
        });
      assert.equal(authorize({ a: 2 }), 1);
      assert.equal(authorize({ a: 4, b: "data_version" }), 0);
      assert.equal(authorize({ a: 4, b: "page_size", mp: ["data_version"] }), 1);
      assert.equal(authorize({ a: 7, b: "openbot_metadata" }), 1);
      assert.equal(authorize({ a: 7, b: "openbot_metadata", p: true }), 0);
      assert.equal(authorize({ a: 10, b: "other", pt: ["other"] }), 1);
      assert.equal(authorize({ a: 10, b: "other", pt: [] }), 0);
      assert.equal(authorize({ a: 5, c: "fts5", av: ["fts5"] }), 0);
      assert.equal(authorize({ a: 5, c: "other", av: ["fts5"] }), 1);
      assert.equal(authorize({ a: 6, c: "readfile", df: ["readfile"] }), 1);
      assert.equal(authorize({ a: 6, c: "length", df: ["readfile"] }), 0);
      assert.equal(call<string>("sv", { v: 2, m: "read", s: 1 }), "newer");
      assert.equal(call<string>("sv", { v: 0, m: "write", s: 1 }), "set");
      assert.equal(call<string>("sv", { v: 0, m: "read", s: 1 }), "none");
      assert.equal(call<string>("sv", { v: 1, m: "write", s: 1 }), "none");
      assert.deepEqual(
        call<readonly string[]>("evictOldest", {
          e: [
            ["write:a", 10],
            ["read:a", 30],
            ["write:b", 20],
          ],
          n: 2,
        }),
        ["write:a", "write:b"],
      );
      assert.deepEqual(call<readonly string[]>("cpk", { p: "/data/a.db" }), ["read:/data/a.db", "write:/data/a.db"]);
      assert.equal(call<CellValue>("cellValue", { k: "null", bl: 0, bi: "", nv: null, tx: "", x: 4 }), null);
      assert.deepEqual(call<CellValue>("cellValue", { k: "bytes", bl: 3, bi: "", nv: null, tx: "", x: 4 }), {
        blobBytes: 3,
      });
      assert.equal(call<CellValue>("cellValue", { k: "bigint", bl: 0, bi: "123", nv: null, tx: "", x: 4 }), 123);
      assert.equal(
        call<CellValue>("cellValue", { k: "bigint", bl: 0, bi: "9007199254740992", nv: null, tx: "", x: 4 }),
        "9007199254740992",
      );
      assert.equal(call<CellValue>("cellValue", { k: "number", bl: 0, bi: "", nv: 4.5, tx: "", x: 4 }), 4.5);
      assert.equal(
        call<CellValue>("cellValue", { k: "text", bl: 0, bi: "", nv: null, tx: "hola mundo bonito", x: 4 }),
        "hola…",
      );
      assert.deepEqual(call<DynamicRecord>("writeResult", { c: 2, rn: 7, rb: null }), {
        columns: [],
        rows: [],
        truncated: false,
        changes: 2,
        lastInsertRowid: 7,
      });
      assert.equal(
        call<DynamicRecord>("writeResult", { c: 1, rn: null, rb: "9007199254740991" }).lastInsertRowid,
        9_007_199_254_740_991,
      );
      assert.equal(
        call<DynamicRecord>("writeResult", { c: 1, rn: null, rb: "9007199254740992" }).lastInsertRowid,
        null,
      );
      assert.equal(
        call<string>("hostMessage", { k: 0, b: "agent-data.db" }),
        "agent-data.db does not exist yet. Write something to it first.",
      );
      assert.equal(
        call<string>("hostMessage", { k: 1, d: 3, m: 1 }),
        "A newer version of OpenBot made the shared tables file (schema 3; this version reads 1). Nothing was read or changed. Install the newer version of OpenBot to use the shared tables.",
      );
      assert.equal(call<string>("hostMessage", { k: 2 }), "Shared data is unavailable in this build.");
      const redacted = call<FailureResult>("rf", {
        f: { kind: "sqlite", message: "open /tmp/data/agent-data.db failed", sqliteCode: 5 },
        p: "/tmp/data/agent-data.db",
      });
      assert.deepEqual(redacted, {
        kind: "sqlite",
        message: "open agent-data.db failed",
        sqliteCode: 5,
      });
      assert.deepEqual(
        call<FailureResult>("df", {
          c: 13,
          m: "disk full",
          o: "write",
          p: "/tmp/agent-data.db",
        }),
        {
          kind: "size-limit",
          message: "The shared database reached its 256 MB limit. Delete rows or tables that are no longer needed.",
          sqliteCode: 13,
        },
      );
      assert.deepEqual(
        call<FailureResult>("df", {
          c: 8,
          m: "attempt to write a readonly database",
          o: "write",
          p: "/tmp/agent-data.db",
        }),
        {
          kind: "sqlite",
          message:
            "Nothing was saved, because OpenBot does not have permission to change the shared tables file or its Data folder. The user account that runs OpenBot needs permission to change that folder and the files in it.",
          sqliteCode: 8,
        },
      );
      assert.deepEqual(call<FailureResult>("df", { c: 5, m: "locked", o: "read", p: "/tmp/a.db" }), {
        kind: "busy",
        message: "The shared database was busy with another statement. Try the call again.",
        sqliteCode: 5,
      });
      assert.deepEqual(call<FailureResult>("df", { c: null, m: "not authorized", o: "read", p: "/tmp/a.db" }), {
        kind: "not-authorized",
        message:
          "SQLite refused part of this statement. ATTACH, DETACH, PRAGMA, VACUUM, extensions, and TEMP triggers are not available, and a table another agent created cannot be dropped, altered, or given a trigger.",
      });
      assert.deepEqual(call<FailureResult>("df", { c: 1, m: "open /tmp/a.db failed", o: "read", p: "/tmp/a.db" }), {
        kind: "sqlite",
        message: "open a.db failed",
        sqliteCode: 1,
      });
      assert.deepEqual(
        call<readonly (readonly [string, number])[]>("rcl", {
          e: [
            { p: "/d", o: true, m: null, b: 448 },
            { p: "/f", o: false, m: null, b: 384 },
            { p: "/g", o: false, m: 384, b: 448 },
          ],
        }),
        [["/g", 448]],
      );
    },
  },
];

interface CaseResult {
  readonly name: string;
  readonly pass: boolean | null;
}

let available = true;
try {
  call<string>("hostMessage", { k: 2 });
} catch {
  available = false;
}

if (!available) {
  const report = {
    ok: false,
    status: "pending-native-bridge-build",
    total: checks.length,
    failed: 0,
    cases: checks.map((entry) => ({ name: entry.name, pass: null })),
    script: "scripts/agent-store-logic-native-e2e.ts",
    reason:
      "agent_store_logic.rs is not yet built into native/target/release/libopenbot_backend_bridge; the coordinator builds after all agents finish and reruns this script.",
  };
  writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: false, status: report.status, total: report.total })}\n`);
  process.exit(0);
}

const results: CaseResult[] = [];
for (const entry of checks) {
  let pass = false;
  try {
    entry.run();
    pass = true;
  } catch {
    pass = false;
  }
  results.push({ name: entry.name, pass });
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  ok: failed.length === 0,
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: report.ok, total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} agent store logic case(s) differ. See ${join(out, "report.json")}`);
}
