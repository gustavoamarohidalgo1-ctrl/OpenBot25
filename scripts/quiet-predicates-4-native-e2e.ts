import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const quietPredicatesOps = nativeInlineAdapter("agent/quiet-predicates", "openbot_native_quiet_predicates_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "quiet-predicates-4-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const cases: {
  name: string;
  fields: Parameters<typeof quietPredicatesOps.quietNarrationNative>[0];
  expected: boolean;
}[] = [
  {
    name: "shown",
    fields: { author: "assistant", itemType: "commentary", isNarration: true, isNoUpdate: false, shows: true },
    expected: true,
  },
  {
    name: "user",
    fields: { author: "user", itemType: "commentary", isNarration: true, isNoUpdate: false, shows: true },
    expected: false,
  },
  {
    name: "not-narration",
    fields: { author: "assistant", itemType: "commentary", isNarration: false, isNoUpdate: false, shows: true },
    expected: false,
  },
  {
    name: "no-update",
    fields: { author: "assistant", itemType: "commentary", isNarration: true, isNoUpdate: true, shows: true },
    expected: false,
  },
  {
    name: "already-shown",
    fields: { author: "assistant", itemType: "commentary", isNarration: true, isNoUpdate: false, shows: false },
    expected: false,
  },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = quietPredicatesOps.quietNarrationNative(entry.fields);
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
  throw new Error(`${report.failed} quiet predicates 4 case(s) differ. See ${join(outDir, "report.json")}`);
}
