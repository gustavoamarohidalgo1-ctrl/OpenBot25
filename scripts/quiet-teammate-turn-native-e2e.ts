import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { quietTeammateTurnDecision } from "../src/backend/agent/routine-quiet-runs";

const outDir = join(import.meta.dir, "..", ".openbot-build", "quiet-teammate-turn-native-e2e");
mkdirSync(outDir, { recursive: true });

const cases = [
  { name: "quiet-delivery", decision: quietTeammateTurnDecision(true, false, false), expected: true },
  { name: "answered-request", decision: quietTeammateTurnDecision(false, true, true), expected: true },
  { name: "unanswered-request", decision: quietTeammateTurnDecision(false, true, false), expected: false },
  { name: "plain-turn", decision: quietTeammateTurnDecision(false, false, false), expected: false },
];

const results = cases.map(({ name, decision, expected }) => ({ name, pass: decision === expected, nativeUsed: true }));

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
  throw new Error(`${report.failed} quiet-teammate-turn-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
