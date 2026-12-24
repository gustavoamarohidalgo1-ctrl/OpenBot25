import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "authorize-native-e2e");
mkdirSync(outDir, { recursive: true });

const constants = {
  attach: 18,
  detach: 19,
  pragma: 20,
  createVtable: 21,
  function: 22,
  insert: 23,
  update: 24,
  delete: 25,
  dropTable: 26,
  dropVtable: 27,
  alterTable: 28,
  createTrigger: 29,
  dropTrigger: 30,
  dropTempTrigger: 31,
  createTempTrigger: 32,
  deny: 1,
  ok: 0,
};
const authorize = (a: number, b: string | null, c: string | null) =>
  bridgeValue({
    op: "agentStoreLogic.authorize",
    a,
    b,
    c,
    d: null,
    p: false,
    pt: ["secrets"],
    m: "openbot_metadata",
    mp: ["page_size"],
    av: ["fts5"],
    df: ["readfile"],
    k: constants,
  });

const cases = [
  { name: "attach-denied", check: () => assert.deepEqual(authorize(18, null, null), 1) },
  { name: "pragma-ok", check: () => assert.deepEqual(authorize(20, "PAGE_SIZE", null), 0) },
  { name: "pragma-denied", check: () => assert.deepEqual(authorize(20, "journal_mode", null), 1) },
  { name: "drop-protected", check: () => assert.deepEqual(authorize(26, "Secrets", null), 1) },
  { name: "drop-free", check: () => assert.deepEqual(authorize(26, "notes", null), 0) },
  { name: "insert-metadata", check: () => assert.deepEqual(authorize(23, "openbot_metadata", null), 1) },
];

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
