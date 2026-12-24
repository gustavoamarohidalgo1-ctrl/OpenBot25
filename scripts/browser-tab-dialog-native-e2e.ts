import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { dialogTabResult } from "../src/backend/browser-tab-operations";

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-tab-dialog-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results: CaseResult[] = [
  {
    name: "agent-dialog",
    pass: matches(dialogTabResult("tab-1", { id: "d1", type: "confirm", message: "Sure?", agent: true }), {
      tabId: "tab-1",
      dialog: { id: "d1", type: "confirm", message: "Sure?" },
      note: "The page opened a dialog. Answer it with handle_dialog. Do not repeat the action: its input reached the page.",
    }),
  },
  {
    name: "person-dialog",
    pass: matches(dialogTabResult("tab-2", { id: "d2", type: "alert", message: "Hi", agent: false }), {
      tabId: "tab-2",
      dialog: { type: "alert", message: "Hi" },
      note: "The page opened a dialog that only a person can answer. Ask the user to answer it, then read the tab again.",
    }),
  },
];

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} browser-tab-dialog-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
