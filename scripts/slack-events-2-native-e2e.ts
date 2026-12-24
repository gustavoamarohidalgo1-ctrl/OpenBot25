import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative1 = nativeAdapter("messaging/slack/slack-events");
const operations = callNative1.api;

const slackEventsOps = operations;

const outDir = join(import.meta.dir, "..", ".openbot-build", "slack-events-2-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const mentionPayload = {
  team_id: "T1",
  event: {
    type: "app_mention",
    channel: "C1",
    ts: "1700.1",
    user: "U2",
    text: "<@UBOT> hello <@U9>",
    files: [
      { id: "F1", url_private_download: "https://files.example/f1", name: "a.txt", mimetype: "text/plain", size: 12 },
    ],
  },
};
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check("app-mention", parseNative(slackEventsOps.slackInboundMessageNative(mentionPayload, "T1", "UBOT")), {
  dedupKey: "C1:1700.1",
  platformChannelId: "C1",
  platformMessageId: "1700.1",
  authorId: "U2",
  text: "hello @U9",
  mentionedUserIds: ["U9"],
  files: [{ id: "F1", name: "a.txt", mimeType: "text/plain", size: 12, url: "https://files.example/f1" }],
  threadKey: "1700.1",
  target: { platformChannelId: "C1", replyThreadId: "1700.1" },
  isDirect: false,
  requiresLink: false,
  mentioned: true,
});
check("wrong-team", slackEventsOps.slackInboundMessageNative(mentionPayload, "T2", "UBOT"), "");
check(
  "bot-message",
  slackEventsOps.slackInboundMessageNative(
    { team_id: "T1", event: { type: "message", channel: "C1", ts: "1", user: "UBOT", text: "hi" } },
    "T1",
    "UBOT",
  ),
  "",
);
check(
  "direct-message",
  parseNative(
    slackEventsOps.slackInboundMessageNative(
      {
        team_id: "T1",
        event: { type: "message", channel_type: "im", channel: "C9", ts: "2", user: "U3", text: "hey" },
      },
      "T1",
      "UBOT",
    ),
  ),
  {
    dedupKey: "C9:2",
    platformChannelId: "C9",
    platformMessageId: "2",
    authorId: "U3",
    text: "hey",
    mentionedUserIds: [],
    files: [],
    threadKey: "2",
    target: { platformChannelId: "C9", replyThreadId: "2" },
    isDirect: true,
    requiresLink: false,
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
  throw new Error(`${report.failed} slack events 2 case(s) differ. See ${join(outDir, "report.json")}`);
}
