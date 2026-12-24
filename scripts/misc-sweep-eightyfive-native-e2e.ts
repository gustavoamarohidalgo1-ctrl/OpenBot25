import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createNativeRequest, nativeAdapter } from "../src/backend/native-request";

import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const databaseCoreOps = nativeAdapter("database/database-core").api;
const { cancelDecisionNative } = createNativeRequest("openbot_cli_login_flow", "utf8_growing").operations("agent/cli-login-flow");

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eightyfive-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(results, "cancel-with-message", cancelDecisionNative({ pendingFound: true, messagePresent: true }), {
  code: "withMessage",
});
push(results, "stored-sequence-found", databaseCoreOps.storedSequenceDecisionNative({ rowFound: true, seqValue: 42 }), {
  sequence: 42,
});

push(
  results,
  "outgoing-classification",
  mailboxStoreOps.outgoingClassificationNative({ senderIsAgentSelf: true, onlyToSelf: false }),
  {
    outgoing: true,
  },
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
  throw new Error(`${report.failed} misc sweep eightyfive case(s) differ. See ${join(outDir, "report.json")}`);
}
