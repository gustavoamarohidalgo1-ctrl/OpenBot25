import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeInlineAdapter } from "../src/backend/native-request";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const providerRuntimeOps = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtyone-native-e2e");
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
  "fallback-return-false",
  providerRuntimeOps.fallbackDecisionNative({
    cliSource: "bundle",
    installedSource: "system",
    installedIncomplete: false,
    fallbackHas: false,
    providerIsOpencode: false,
    sameMajor: true,
  }),
  { code: "returnFalse" },
);
push(
  results,
  "clear-for-turn-flags",
  attentionRegistryOps.clearForTurnNative({
    completed: true,
    prompts: [
      { threadMatch: true, turnMatch: true, outlives: false },
      { threadMatch: true, turnMatch: true, outlives: true },
    ],
    approvals: [{ threadMatch: true, turnOk: true }],
    takeovers: [{ threadMatch: true, turnMatch: true, skipByCompleted: false }],
    held: [{ threadMatch: false, turnMatch: true }],
  }),
  { expirePrompts: [true, false], cancelApprovals: [true], resolveTakeovers: [true], deleteHeld: [false] },
);
push(
  results,
  "user-request-found",
  mailboxStoreOps.userRequestOfReplyNative({
    startMessageId: "m1",
    messages: [
      { id: "m1", isAnswer: true, senderKind: "agent" },
      { id: "m2", isAnswer: false, senderKind: "user" },
    ],
    requestOf: [{ messageId: "m1", requestId: "r1" }],
    sourceTurns: [{ messageId: "r1", turnId: "t1" }],
    deliveries: [{ messageId: "m2", turnId: "t1", previousTurnIds: [], continuationTurnIds: [] }],
  }),
  { found: true, turnId: "t1" },
);
push(
  results,
  "require-tab-held",
  browserHostOps.requireToolTabNative({
    tabFound: true,
    closedUsable: false,
    canUseTab: true,
    secretPresent: false,
    secretSkip: false,
    takeover: false,
    heldByUser: true,
    dialogPresent: false,
    dialogTool: false,
    dialogOwned: false,
  }),
  { code: "throwHeld" },
);

push(
  results,
  "drop-retried-proceed",
  turnLifecycleOps.dropRetriedDecisionNative({
    retriedPresent: true,
    singleReplacement: false,
    threadIdPresent: true,
    replacedCount: 2,
  }),
  { code: "proceed" },
);
push(
  results,
  "conversation-index-reuse",
  mailboxStoreOps.conversationIndexDecisionNative({
    unsaved: false,
    keptPresent: true,
    sameState: true,
    sameMessages: true,
    sameDeliveries: true,
    sameIdempotency: true,
  }),
  { reuseKept: true },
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
  throw new Error(`${report.failed} misc sweep sixtyone case(s) differ. See ${join(outDir, "report.json")}`);
}
