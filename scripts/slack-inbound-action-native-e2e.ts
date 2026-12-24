import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const callNative1 = nativeAdapter("messaging/slack/slack-events");
const operations = callNative1.api;

const slackEventsOps = operations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "slack-inbound-action-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | null | undefined): object | string | null | undefined {
  return text === undefined || text === null ? text : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  slackEventsOps.slackInboundActionNative({
    payload: {
      type: "block_actions",
      team: { id: "T1" },
      user: { id: "U1" },
      channel: { id: "C1" },
      message: { ts: "111.222", thread_ts: "111.111" },
      actions: [{ action_id: "openbot_accept", value: "tok1" }],
    },
    workspaceId: "T1",
    acceptId: "openbot_accept",
    declineId: "openbot_decline",
    stopId: "openbot_stop",
  }),
);
results.push({
  name: "inbound-action",
  pass:
    isDynamicRecord(native) &&
    native.type === "approval" &&
    native.decision === "accept" &&
    native.token === "tok1" &&
    native.actorId === "U1" &&
    isDynamicRecord(native.target) &&
    native.target.platformChannelId === "C1" &&
    native.target.replyThreadId === "111.111",
  nativeUsed: native !== undefined && native !== null,
});
const wrongTeam = parseNative(
  slackEventsOps.slackInboundActionNative({
    payload: {
      type: "block_actions",
      team: { id: "T2" },
      user: { id: "U1" },
      channel: { id: "C1" },
      message: { ts: "111.222" },
      actions: [{ action_id: "openbot_accept", value: "tok1" }],
    },
    workspaceId: "T1",
    acceptId: "openbot_accept",
    declineId: "openbot_decline",
    stopId: "openbot_stop",
  }),
);
results.push({
  name: "inbound-action-wrong-team",
  pass: wrongTeam === null,
  nativeUsed: wrongTeam !== undefined,
});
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
  throw new Error(`${report.failed} slack inbound action case(s) differ. See ${join(outDir, "report.json")}`);
}
