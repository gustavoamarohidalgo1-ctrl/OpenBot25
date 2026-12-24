import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";

const { seedPlanNative } = harnessOperations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "seed-plan-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): unknown {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  seedPlanNative({
    columns: [
      { name: "id", type: "INTEGER", notNull: true },
      { name: "label", type: "TEXT", notNull: false },
    ],
    attempts: [{ row: 0, values: { id: 1, label: "generic" } }],
    specials: [{ label: "special" }],
  }),
);
results.push({
  name: "seed-plan",
  pass:
    Array.isArray(native) &&
    native.length === 1 &&
    typeof native[0] === "object" &&
    native[0] !== null &&
    "values" in native[0] &&
    Array.isArray(native[0].values) &&
    native[0].values[0] === 1 &&
    native[0].values[1] === "special",
  nativeUsed: native !== undefined,
});
const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} seed plan case(s) differ. See ${join(outDir, "report.json")}`);
}
