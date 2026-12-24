import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import {
  answeredRequestId,
  isFillerAnswer,
  mayBecomeNoUpdateAnswer,
  quietTeammateDelivery,
} from "../src/backend/agent/routine-quiet-runs";

const quietPredicatesOps = nativeInlineAdapter("agent/quiet-predicates", "openbot_native_quiet_predicates_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "quiet-predicates-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function delivery(overrides: {
  readonly sender?: { readonly kind: string; readonly agentId?: string };
  readonly recipientAgentId?: string;
  readonly expectsReply?: boolean;
  readonly replyToMessageId?: string | null;
}): Parameters<typeof quietTeammateDelivery>[0] {
  return JSON.parse(
    JSON.stringify({
      sender: { kind: "agent", agentId: "a1" },
      recipientAgentId: "a2",
      expectsReply: false,
      replyToMessageId: null,
      ...overrides,
    }),
  );
}
const results: CaseResult[] = [];
function both(name: string, wiredFn: () => unknown, nativeFn: () => unknown): void {
  process.env.OPENBOT_QUIET_PREDICATES_DISABLED = "1";
  const expected = wiredFn();
  delete process.env.OPENBOT_QUIET_PREDICATES_DISABLED;
  const native = nativeFn();
  const wired = wiredFn();
  process.env.OPENBOT_QUIET_PREDICATES_DISABLED = "1";
  const fallback = wiredFn();
  delete process.env.OPENBOT_QUIET_PREDICATES_DISABLED;
  results.push({
    name,
    pass: wired === expected && fallback === expected && native === expected,
    nativeUsed: native !== undefined,
  });
}
const plain = delivery({});
const withReply = delivery({ replyToMessageId: "m1" });
const fromUser = delivery({ sender: { kind: "user" } });
both(
  "quiet-teammate-plain",
  () => quietTeammateDelivery(plain, () => false),
  () =>
    quietPredicatesOps.quietTeammateDeliveryNative({
      senderKind: "agent",
      senderAgentId: "a1",
      recipientAgentId: "a2",
      expectsReply: false,
      hasReplyTo: false,
      followsUp: false,
    }),
);
both(
  "quiet-teammate-reply-follows",
  () => quietTeammateDelivery(withReply, () => true),
  () =>
    quietPredicatesOps.quietTeammateDeliveryNative({
      senderKind: "agent",
      senderAgentId: "a1",
      recipientAgentId: "a2",
      expectsReply: false,
      hasReplyTo: true,
      followsUp: true,
    }),
);
both(
  "quiet-teammate-reply-not-follows",
  () => quietTeammateDelivery(withReply, () => false),
  () =>
    quietPredicatesOps.quietTeammateDeliveryNative({
      senderKind: "agent",
      senderAgentId: "a1",
      recipientAgentId: "a2",
      expectsReply: false,
      hasReplyTo: true,
      followsUp: false,
    }),
);
both(
  "quiet-teammate-user",
  () => quietTeammateDelivery(fromUser, () => false),
  () =>
    quietPredicatesOps.quietTeammateDeliveryNative({
      senderKind: "user",
      senderAgentId: "",
      recipientAgentId: "a2",
      expectsReply: false,
      hasReplyTo: false,
      followsUp: false,
    }),
);
both(
  "answered-plain",
  () => answeredRequestId(plain),
  () => {
    const v = quietPredicatesOps.answeredRequestIdNative({
      senderKind: "agent",
      expectsReply: false,
      hasReplyTo: false,
      replyToId: null,
    });
    return v === undefined ? undefined : v === "" ? null : v;
  },
);
both(
  "answered-with-reply",
  () => answeredRequestId(withReply),
  () => {
    const v = quietPredicatesOps.answeredRequestIdNative({
      senderKind: "agent",
      expectsReply: false,
      hasReplyTo: true,
      replyToId: "m1",
    });
    return v === undefined ? undefined : v === "" ? null : v;
  },
);
both(
  "may-become-prefix",
  () => mayBecomeNoUpdateAnswer("[[no-up"),
  () => quietPredicatesOps.mayBecomeNoUpdateAnswerNative("[[no-up"),
);
both(
  "may-become-silent",
  () => mayBecomeNoUpdateAnswer(" [sil"),
  () => quietPredicatesOps.mayBecomeNoUpdateAnswerNative(" [sil"),
);
both(
  "may-become-no",
  () => mayBecomeNoUpdateAnswer("hello"),
  () => quietPredicatesOps.mayBecomeNoUpdateAnswerNative("hello"),
);
both(
  "filler-plain",
  () => isFillerAnswer("no output"),
  () => quietPredicatesOps.isFillerAnswerNative("no output"),
);
both(
  "filler-decorated",
  () => isFillerAnswer("  No   reply. "),
  () => quietPredicatesOps.isFillerAnswerNative("  No   reply. "),
);
both(
  "filler-no",
  () => isFillerAnswer("all done"),
  () => quietPredicatesOps.isFillerAnswerNative("all done"),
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
  throw new Error(`${report.failed} quiet predicates case(s) differ. See ${join(outDir, "report.json")}`);
}
