import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import queries from "../native/openbot-native/queries.json";
import { cachedRead, readQuery } from "../src/backend/database/read-query";
import { nativeStringFilter } from "../src/backend/native-request";

const output = resolve(import.meta.dirname, "../.openbot-build/read-query-native-e2e");
const assemble = nativeStringFilter("openbot_native_read_query_v1");
const digest = createHash("sha256").update(JSON.stringify(queries)).digest("hex");
let cases = 0;
for (const [name, plan] of Object.entries(queries)) {
  const slots = Object.keys(plan.arguments);
  for (const fragment of ["", "?, ?", "'á 🧭'\n@{0}"]) {
    const values = slots.map((index) => (fragment ? fragment + index : ""));
    const sql = plan.lines.join("\n").replace(/@\{(\d+)\}/gu, (_, index: string) => {
      const fragmentValue = values[Number(index)];
      assert.ok(fragmentValue !== undefined);
      return fragmentValue;
    });
    assert.equal(assemble(JSON.stringify([digest, name, values])), sql, name);
    cases++;
  }
  assert.equal(assemble(JSON.stringify([digest, name, [...slots, "extra"]])), null);
}
assert.equal(assemble(JSON.stringify(["wrong", "agentWaitStore.count", []])), null);
assert.equal(assemble(JSON.stringify([digest, "missing", []])), null);
const db = new DatabaseSync(":memory:");
const prior = process.env.OPENBOT_READ_QUERY_DISABLED;
try {
  db.exec("CREATE TABLE agent_waits (agent_id TEXT, wait_id TEXT, created_at TEXT)");
  const insert = db.prepare("INSERT INTO agent_waits VALUES (?,?,?)");
  const agent = "a' OR 1=1 --";
  insert.run(agent, "second", "2026-01-02");
  insert.run("other", "private", "2026-01-01");
  insert.run(agent, "first", "2026-01-01");
  for (const disabled of ["1", "0"]) {
    process.env.OPENBOT_READ_QUERY_DISABLED = disabled;
    assert.deepEqual(
      readQuery(db, "agentWaitStore.list")
        .rows(agent)
        .map((r) => r.wait_id),
      ["first", "second"],
    );
    assert.equal(cachedRead(db, "agentWaitStore.count").row(agent)?.waits, 2);
    assert.equal(readQuery(db, "agentWaitStore.get").row(agent, "private"), null);
    assert.equal(readQuery(db, "agentWaitStore.get").row(agent, "first")?.agent_id, agent);
  }
} finally {
  db.close();
  if (prior === undefined) delete process.env.OPENBOT_READ_QUERY_DISABLED;
  else process.env.OPENBOT_READ_QUERY_DISABLED = prior;
}
mkdirSync(output, { recursive: true });
const report = JSON.stringify({ queries: Object.keys(queries).length, cases, sqliteCases: 8, ok: true });
writeFileSync(resolve(output, "report.json"), `${report}\n`);
process.stdout.write(`${report}\n`);
