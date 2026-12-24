import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { bridgeValue } from "../src/backend/rust-backend";

const flow = (action: string, fields: DynamicRecord) => bridgeValue({ op: `claudeHistoryFlow.${action}`, ...fields });
const row = (key: string, value: string) => ({ key, value });
const stored = [
  row("dev", "1"),
  row("ino", "2"),
  row("size", "3"),
  row("mtime_ms", "4"),
  row("prefix_hash", "abc"),
  row("scan_offset", "5"),
  row("scan_hash", "def"),
];
const state = { dev: 1, ino: 2, size: 3, mtimeMs: 4, prefixHash: "abc", scanOffset: 5, scanHash: "def" };
const read = (rows: unknown[]) => flow("hs", { r: rows });

function refused(run: () => unknown): boolean {
  try {
    run();
    return false;
  } catch {
    return true;
  }
}

const cases = [
  { name: "history-state-ok", run: () => read(stored), expected: { s: state, e: null } },
  { name: "history-state-missing", run: () => read([row("dev", "1")]), expected: { s: null, e: null } },
  { name: "history-state-empty", run: () => read([]), expected: { s: null, e: null } },
  {
    name: "history-state-fraction",
    run: () => read(stored.map((entry) => (entry.key === "mtime_ms" ? row("mtime_ms", "4.25") : entry))),
    expected: { s: { ...state, mtimeMs: 4.25 }, e: null },
  },
  {
    name: "history-state-bad-value",
    run: () => read([{ key: "dev", value: 1 }]),
    expected: { s: null, e: "Invalid SQLite column value." },
  },
  {
    name: "history-state-bad-number",
    run: () => refused(() => read(stored.map((entry) => (entry.key === "size" ? row("size", "many") : entry)))),
    expected: true,
  },
  {
    name: "history-state-write",
    run: () =>
      flow("hsr", { i: { dev: 1, ino: 2, size: 3, mtimeMs: 4, prefixHash: "abc" }, o: 5, h: "def" }),
    expected: stored.map(({ key, value }) => [key, value]),
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "history-state-rows-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} history-state-rows-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
