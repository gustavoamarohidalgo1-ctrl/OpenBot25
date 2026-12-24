import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { required } from "../src/backend/routine-store-native";

const { routineHoldUntilStartNative } = required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-hold-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: {
  name: string;
  fields: Parameters<typeof routineHoldUntilStartNative>[0];
  expected: string;
}[] = [
  {
    name: "not-restart",
    fields: { restart: false, untilMs: 1000, sinceMs: 500, startedAtMs: 2000, limitMs: 1800000 },
    expected: "",
  },
  {
    name: "before-until",
    fields: { restart: true, untilMs: 3000, sinceMs: 500, startedAtMs: 2000, limitMs: 1800000 },
    expected: "",
  },
  {
    name: "too-late",
    fields: { restart: true, untilMs: 1000, sinceMs: 500, startedAtMs: 1900000, limitMs: 1800000 },
    expected: "",
  },
  {
    name: "restarted",
    fields: { restart: true, untilMs: 1000, sinceMs: 500, startedAtMs: 2000, limitMs: 1800000 },
    expected: '{"since":500,"until":2000,"restart":true}',
  },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = routineHoldUntilStartNative(entry.fields);
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
}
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
  throw new Error(`${report.failed} routine hold case(s) differ. See ${join(outDir, "report.json")}`);
}
