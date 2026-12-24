import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-seventysix-native-e2e");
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

push(
  results,
  "record-page-record",
  browserHostOps.recordPageDecisionNative({ recordsActive: true, placePresent: true }),
  {
    code: "record",
  },
);

const messagingFlow = bridgeValue({ op: "messagingFlow.create" });
push(
  results,
  "delegated-busy",
  bridgeValue({
    op: "turnMessagingLogic.delegatedStatus",
    a: [
      isDynamicRecord(messagingFlow) ? messagingFlow.instance : null,
      [{ agentId: "ann", behindOtherWork: true }],
      [{ id: "ann", name: "Ann" }],
    ],
  }),
  ["status.messaging.delegatedToBusy", "Ann"],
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
  throw new Error(`${report.failed} misc sweep seventysix case(s) differ. See ${join(outDir, "report.json")}`);
}
