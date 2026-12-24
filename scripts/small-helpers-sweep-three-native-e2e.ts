import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
import { operations as harnessOperations } from "../src/backend/migration-harness-native";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const grokClientOps = nativeInlineAdapter("grok-client", "openbot_native_grok_client_v1").required;
const { declarationsNative } = harnessOperations;
const { refusalTextNative } = nativeAdapter("workflow-folders-store").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "small-helpers-sweep-three-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "turn-failure-notice",
  turnLifecycleOps.turnFailureNoticeNative({
    turnId: "turn-9",
    createdAt: "2026-01-01T00:00:00.000Z",
    itemType: "turn_failure",
    text: "Refused",
  }),
  {
    id: "turn-9:turn-failure",
    author: "system",
    source: "system",
    status: "completed",
    createdAt: "2026-01-01T00:00:00.000Z",
    itemType: "turn_failure",
    text: "Refused",
  },
);
push(results, "keep-newest", turnLifecycleOps.keepNewestNative(["a", "b"], "c", 2), {
  turns: ["b", "c"],
  removed: "a",
});
push(results, "keep-newest-existing", turnLifecycleOps.keepNewestNative(["a", "b"], "a", 256), {
  turns: ["a", "b"],
  removed: null,
});

push(
  results,
  "has-config-key",
  grokClientOps.hasConfigKeyNative({ features: { feedback: true } }, "features.feedback"),
  true,
);
push(results, "has-config-key-missing", grokClientOps.hasConfigKeyNative({ features: {} }, "features.feedback"), false);

push(
  results,
  "folder-refusal",
  refusalTextNative("folder-limit", {
    name: "NAME_LIMIT",
    folderLimit: "FOLDER_LIMIT",
    placementLimit: "PLACEMENT",
    folderGone: "GONE",
    missing: "MISSING",
  }),
  "FOLDER_LIMIT",
);
push(
  results,
  "folder-refusal-taken",
  refusalTextNative("taken-id", {
    name: "NAME_LIMIT",
    folderLimit: "FOLDER_LIMIT",
    placementLimit: "PLACEMENT",
    folderGone: "GONE",
    missing: "MISSING",
  }),
  "Invalid workflow folder.",
);

push(
  results,
  "declarations",
  parsed(
    declarationsNative([
      { type: "table", name: "users", tbl_name: "users", sqlTokens: ["CREATE", "TABLE"] },
      { type: "index", name: "idx_users", tbl_name: "users", sqlTokens: ["CREATE", "INDEX"] },
    ]),
  ),
  [
    { type: "table", name: "users", table: "users", sql: ["CREATE", "TABLE"] },
    { type: "index", name: "idx_users", table: "users", sql: ["CREATE", "INDEX"] },
  ],
);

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
  throw new Error(`${report.failed} small helper three case(s) differ. See ${join(outDir, "report.json")}`);
}
