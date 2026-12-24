import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "attention-registry-2-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check(
  "script-note-empty",
  attentionRegistryOps.agentScriptNoteNative({
    tabCount: 0,
    usableTabIds: [],
    hiddenOwners: [],
    reloadRetry: "and retry",
  }),
  "a script that ran with evaluate can still run in this page or in data that this site keeps in the browser. Reload this page and retry",
);
check(
  "script-note-open",
  attentionRegistryOps.agentScriptNoteNative({
    tabCount: 2,
    usableTabIds: ["7", "9"],
    hiddenOwners: ["a tab of another agent"],
    reloadRetry: "and retry",
  }),
  "a script that ran with evaluate can still run in another open tab of this site. Close tabs 7, 9 with close_tab, or navigate them to another site. Ask the user to close a tab of another agent on this site in the Browser panel. list_tabs does not show tabs of other agents or of the user. Then reload this page and retry",
);
check(
  "approval-reply-patch",
  parseNative(
    attentionRegistryOps.approvalReplyNative({
      method: "applyPatchApproval",
      decisionAccept: false,
      rejection: "no",
      permissions: {},
    }),
  ),
  { decision: { denied: { rejection: "no" } } },
);
check(
  "owner-card-call",
  parseNative(
    attentionRegistryOps.ownerCardCallNative({
      answerBeforePresent: true,
      isDynamicToolCall: true,
      agentId: "a1",
      threadId: "t1",
      turnId: "u1",
      tool: "read",
      arguments: { path: "/x" },
      command: "ls",
      reason: "why",
    }),
  ),
  {
    key: '["a1","t1","u1","read",{"path":"/x"},["ls","why"]]',
    scope: '["a1","t1","u1","read"]',
    threadId: "t1",
    turnId: "u1",
  },
);
check(
  "answered-state",
  parseNative(
    attentionRegistryOps.answeredUiBlockStateNative({
      response: { actionId: "ok" },
      outcome: "done",
      includeAutoAnswer: true,
      autoAnswer: { actionId: "auto" },
      includeSender: true,
      sender: { userId: "u1" },
      respondedAt: "2026-01-01T00:00:00.000Z",
    }),
  ),
  {
    status: "answered",
    response: { actionId: "ok" },
    outcome: "done",
    autoAnswer: { actionId: "auto", done: true },
    respondedBy: { userId: "u1" },
    respondedAt: "2026-01-01T00:00:00.000Z",
  },
);
check(
  "ui-block-forbidden",
  attentionRegistryOps.uiBlockAnswerNative({
    read: { actionId: "x" },
    validated: { actionId: "x" },
    hasResponder: true,
    responderPrivileged: false,
    privileged: true,
  }),
  "forbidden",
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
  throw new Error(`${report.failed} attention registry 2 case(s) differ. See ${join(outDir, "report.json")}`);
}
