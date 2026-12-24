import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isDamagedDatabaseCode } from "../src/backend/database/database-check-worker";

const outDir = join(import.meta.dir, "..", ".openbot-build", "damaged-database-code-native-e2e");
mkdirSync(outDir, { recursive: true });

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  { name: "corrupt", actual: isDamagedDatabaseCode(11), expected: true },
  { name: "not-a-database", actual: isDamagedDatabaseCode(26), expected: true },
  { name: "corrupt-extended", actual: isDamagedDatabaseCode(267), expected: true },
  { name: "not-a-database-extended", actual: isDamagedDatabaseCode(538), expected: true },
  { name: "zero", actual: isDamagedDatabaseCode(0), expected: false },
  { name: "busy", actual: isDamagedDatabaseCode(5), expected: false },
  { name: "negative", actual: isDamagedDatabaseCode(-1), expected: false },
  { name: "undefined", actual: isDamagedDatabaseCode(undefined), expected: false },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} damaged database code case(s) differ. See ${join(outDir, "report.json")}`);
