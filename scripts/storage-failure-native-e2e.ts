import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isStorageFailure } from "../src/backend/agent/delta-buffer";

const outDir = join(import.meta.dir, "..", ".openbot-build", "storage-failure-native-e2e");
mkdirSync(outDir, { recursive: true });

const sqliteError = (errcode: number, code = "ERR_SQLITE_ERROR") => Object.assign(new Error("disk"), { code, errcode });

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  { name: "disk-full", actual: isStorageFailure(sqliteError(13)), expected: true },
  { name: "busy", actual: isStorageFailure(sqliteError(5)), expected: true },
  { name: "locked", actual: isStorageFailure(sqliteError(6)), expected: true },
  { name: "input-output", actual: isStorageFailure(sqliteError(10)), expected: true },
  { name: "cannot-open", actual: isStorageFailure(sqliteError(14)), expected: true },
  { name: "extended-busy", actual: isStorageFailure(sqliteError(261)), expected: true },
  { name: "extended-corrupt", actual: isStorageFailure(sqliteError(267)), expected: false },
  { name: "constraint", actual: isStorageFailure(sqliteError(19)), expected: false },
  { name: "other-code", actual: isStorageFailure(sqliteError(13, "OTHER")), expected: false },
  { name: "plain-error", actual: isStorageFailure(new Error("é")), expected: false },
  { name: "not-an-error", actual: isStorageFailure({ code: "ERR_SQLITE_ERROR", errcode: 13 }), expected: false },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} storage failure case(s) differ. See ${join(outDir, "report.json")}`);
