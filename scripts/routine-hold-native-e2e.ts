import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type RoutineHoldWindow, routineHoldUntilStart } from "../src/backend/routine-store";

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-hold-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const START = Date.parse("2026-06-10T08:00:00.000Z");
const LIMIT_MS = 30 * 60_000;
const at = (offset: number) => new Date(START + offset);
const restarted: RoutineHoldWindow = { since: at(500), until: at(1000), restart: true };

const cases: {
  name: string;
  held: RoutineHoldWindow | undefined;
  startedAt: Date;
  expected: RoutineHoldWindow | undefined;
}[] = [
  { name: "none", held: undefined, startedAt: at(2000), expected: undefined },
  ...[
    { name: "not-restart", held: { since: at(500), until: at(1000) }, startedAt: at(2000) },
    { name: "before-until", held: restarted, startedAt: at(500) },
    { name: "at-until", held: restarted, startedAt: at(1000) },
    { name: "too-late", held: restarted, startedAt: at(1001 + LIMIT_MS) },
  ].map((entry) => ({ ...entry, expected: entry.held })),
  { name: "restarted", held: restarted, startedAt: at(2000), expected: { ...restarted, until: at(2000) } },
  {
    name: "at-limit",
    held: restarted,
    startedAt: at(1000 + LIMIT_MS),
    expected: { ...restarted, until: at(1000 + LIMIT_MS) },
  },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const held = routineHoldUntilStart(entry.held, entry.startedAt);
  results.push({ name: entry.name, pass: JSON.stringify(held) === JSON.stringify(entry.expected) });
}
const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} routine hold case(s) differ. See ${join(outDir, "report.json")}`);
}
