import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const providerRuntimeOps = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtyfive-native-e2e");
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
  "answer-return-found",
  mailboxStoreOps.answerReturnNative({
    recipients: ["a1"],
    requests: [
      { sender: { kind: "agent", agentId: "a1" }, messagingReturn: { linkId: "l1" } },
      { sender: { kind: "agent", agentId: "a1" }, messagingReturn: { linkId: "l1" } },
    ],
  }),
  { found: true, origin: { linkId: "l1" } },
);
push(
  results,
  "codex-activity-set-child",
  turnLifecycleOps.codexActivityDecisionNative({
    childPresent: true,
    starts: true,
    kindStarted: true,
    hasChild: false,
  }),
  { code: "setChild", deleteChildAfter: false },
);
push(
  results,
  "results-after-answer",
  turnLifecycleOps.resultsAfterAnswerNative({
    deliveriesCount: 1,
    anyChannelId: false,
    channelForThreadPresent: false,
    deliveries: [{ requestFound: true, turnInSnapshot: true, laterAnswer: true }],
  }),
  { result: true },
);
push(
  results,
  "drop-skipped-welcome",
  turnLifecycleOps.dropSkippedWelcomeNative({
    hasSkipped: true,
    turnId: "t1",
    messages: [
      { id: "t1:notice", author: "system", turnId: null, itemTurnId: null },
      { id: "m1", author: "assistant", turnId: "t1", itemTurnId: null },
      { id: "m2", author: "user", turnId: null, itemTurnId: null },
    ],
  }),
  { removedIds: ["m1", "t1:notice"] },
);
push(
  results,
  "sign-in-message-pi",
  providerRuntimeOps.signInMessageNative({
    provider: "pi",
    customText: null,
    piText: "PI_TEXT",
    museText: "MUSE_TEXT",
    inceptionText: "INC_TEXT",
    deepseekText: "DS_TEXT",
    openrouterText: "OR_TEXT",
    hermesText: "HERMES_TEXT",
    descriptorText: "DESC_TEXT",
  }),
  { message: "PI_TEXT" },
);
push(results, "compaction-loop-guard", turnLifecycleOps.compactionLoopGuardNative({ loopPresent: true }), {
  loopPresent: true,
});
push(
  results,
  "side-client-connect-first",
  providerRuntimeOps.sideClientGuardsNative({
    providerIsAcp: false,
    removingCustomRuntime: false,
    cliPresent: false,
    clientsHas: true,
    accountPresent: false,
    accountsSupported: false,
  }),
  { code: "connectFirst" },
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
  throw new Error(`${report.failed} misc sweep sixtyfive case(s) differ. See ${join(outDir, "report.json")}`);
}
