import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
const acpAgentCheckOps = nativeInlineAdapter("acp-agent-check", "openbot_native_acp_agent_check_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fortythree-native-e2e");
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
  "consume-event-reply-match",
  acpAgentCheckOps.consumeEventReplyNative({
    delta: "retry-me",
    itemId: "item-1",
    turnText: "prefix ",
    hasFailure: false,
    failureReply: "",
    redactedFailureReply: "",
    pendingAnswerStart: null,
    eventReplies: [{ failure: null, reply: "retry-me" }],
    retryingModel: false,
    eventRetries: 0,
  }),
  {
    consumed: true,
    failureHandled: false,
    pendingStart: null,
    turnText: "prefix ",
    deltaItemId: "item-1",
    deltaText: "",
    matchedIndex: 0,
    matchedFailureNull: true,
    matchedEvent: { failure: null, reply: "retry-me" },
    progressKind: "serverError",
    progressAttempt: 1,
    retryingModelNew: true,
    eventRetriesNew: 1,
  },
);
push(
  results,
  "consume-event-reply-recover",
  acpAgentCheckOps.consumeEventReplyNative({
    delta: "other",
    itemId: null,
    turnText: "",
    hasFailure: true,
    failureReply: "oops",
    redactedFailureReply: "oops",
    pendingAnswerStart: { method: "item/started" },
    eventReplies: [],
    retryingModel: true,
    eventRetries: 2,
  }),
  {
    consumed: false,
    failureHandled: true,
    pendingStart: { method: "item/started" },
    turnText: "oops",
    deltaItemId: null,
    deltaText: "oops",
    matchedIndex: -1,
    matchedFailureNull: false,
    matchedEvent: null,
    progressKind: "recovered",
    progressAttempt: 2,
    retryingModelNew: false,
    eventRetriesNew: 2,
  },
);
push(
  results,
  "after-item-plan",
  acpAgentCheckOps.afterItemNotificationNative({
    methodItem: true,
    outIsRecord: true,
    heldPresent: true,
    hasChildUpdates: false,
    planCondition: true,
    stepsPresent: true,
    steps: [{ text: "step 1" }],
  }),
  { action: "ok", childHandled: false, planHandled: true, steps: [{ text: "step 1" }] },
);
push(
  results,
  "fold-subagent-item",
  acpAgentCheckOps.foldSubagentItemNative({
    methodItem: true,
    outIsRecord: true,
    hasSubagentTools: true,
    heldPresent: true,
    turnIdEmpty: false,
  }),
  "fold",
);
push(
  results,
  "fold-subagent-item-ignore",
  acpAgentCheckOps.foldSubagentItemNative({
    methodItem: false,
    outIsRecord: true,
    hasSubagentTools: true,
    heldPresent: true,
    turnIdEmpty: false,
  }),
  "ignore",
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
  throw new Error(`${report.failed} misc sweep fortythree case(s) differ. See ${join(outDir, "report.json")}`);
}
