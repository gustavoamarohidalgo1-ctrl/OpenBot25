import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const handoff = nativeInlineAdapter("agent/handoff-history", "openbot_native_handoff_history_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "handoff-routine-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check(
  "newest-messages",
  handoff.select("text", {
    op: "newestMessages",
    rows: [
      { id: "m1", rendered: "first" },
      { id: "m2", rendered: "second" },
    ],
    orderedIds: ["m1", "m2"],
    budget: 100,
    excerptLimit: 2000,
  }),
  JSON.stringify({ text: "first\n\nsecond", size: 15 }),
);
check(
  "render-routine",
  handoff.required.renderRoutineHandoffNative({
    header: "HEADER",
    runsHeader: "RUNS",
    chatHeader: "CHAT",
    handoffEnd: "END",
    runsText: "old run",
    recentText: "new chat",
  }),
  "HEADER\n\nRUNS\n\nold run\n\nCHAT\n\nnew chat\n\nEND",
);
check(
  "render-routine-empty",
  handoff.required.renderRoutineHandoffNative({
    header: "HEADER",
    runsHeader: "RUNS",
    chatHeader: "CHAT",
    handoffEnd: "END",
    runsText: "",
    recentText: "",
  }),
  "",
);
const rows = [
  { id: "m1", rendered: "first é" },
  { id: "m2", rendered: "second" },
];
const routine = (runs: unknown, recent: unknown) =>
  handoff.select("nullableText", { op: "routineHandoff", header: "HEADER", handoffEnd: "END", runs, recent });
check(
  "routine-handoff",
  routine({ rows: rows.slice(0, 1), orderedIds: ["m1"] }, { rows, orderedIds: ["m2", "m1"] }),
  "HEADER\n\n--- earlier runs of this routine (its own thread) ---\n\nfirst é\n\n--- recent messages ---\n\nsecond\n\nfirst é\n\nEND",
);
check("routine-handoff-empty", routine(null, { rows: [], orderedIds: [] }), null);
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
  throw new Error(`${report.failed} handoff routine case(s) differ. See ${join(outDir, "report.json")}`);
}
