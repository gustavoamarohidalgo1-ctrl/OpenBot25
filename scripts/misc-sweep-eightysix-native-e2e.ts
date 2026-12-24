import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { createNativeRequest } from "../src/backend/native-request";

const runtimeOpenGuardNative = createNativeRequest("openbot_whatsapp_session","utf8_growing").operations("messaging/whatsapp/whatsapp-runtime").runtimeOpenGuardNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-eightysix-native-e2e");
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

push(results, "runtime-open-reuse", runtimeOpenGuardNative({ currentPresent: true }), { code: "reuse" });
push(
  results,
  "answered-in-report",
  mailboxStoreOps.answeredInReportTurnNative({
    requesterFound: true,
    deliveries: [
      {
        recipientMatches: true,
        statusCompleted: true,
        turnPresent: true,
        reportTaskMatches: true,
        reportHoldsRequest: true,
        hasAgentMessage: true,
      },
    ],
  }),
  { answered: true },
);
push(
  results,
  "background-bounds-tiny",
  browserHostOps.backgroundBoundsDecisionNative({ showsInBackground: true, win32NotMinimized: false }),
  { code: "tiny" },
);
push(
  results,
  "end-codex-ignore",
  turnLifecycleOps.endCodexChildDecisionNative({
    parentFound: true,
    parentTurnRunning: true,
    currentFound: false,
    workingPresent: false,
  }),
  { code: "ignore" },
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
  throw new Error(`${report.failed} misc sweep eightysix case(s) differ. See ${join(outDir, "report.json")}`);
}
