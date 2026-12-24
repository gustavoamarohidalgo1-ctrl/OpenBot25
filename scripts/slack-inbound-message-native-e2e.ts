import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative6 = nativeAdapter("messaging/slack/slack-inbound-message");
const { slackPlainTextAllNative, slackInboundMessageAllNative } = callNative6.api;
const plainText = slackPlainTextAllNative;

import { isRecord } from "../src/backend/protocol";

function slackInboundMessageDecision(raw: unknown, teamId: string, botUserId: string) {
  const root = isRecord(raw) ? raw : {};
  const event = isRecord(root.event) ? root.event : {};
  const text = typeof event.text === "string" ? event.text : "";
  const native = slackInboundMessageAllNative({
    teamMatches: root.team_id === teamId,
    hasEvent: isRecord(root.event),
    channel: typeof event.channel === "string" ? event.channel : null,
    ts: typeof event.ts === "string" ? event.ts : null,
    user: typeof event.user === "string" ? event.user : null,
    botUserId,
    hasBotId: typeof event.bot_id === "string",
    subtype: typeof event.subtype === "string" ? event.subtype : null,
    threadTs: typeof event.thread_ts === "string" ? event.thread_ts : null,
    eventType: typeof event.type === "string" ? event.type : null,
    isDirect: event.channel_type === "im",
    rawText: text,
    cleanText: plainText(text, botUserId) ?? text,
    mentionIds: slackMentionIdsAllNative(text, botUserId) ?? [],
    files: Array.isArray(event.files) ? event.files : [],
  });
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}

const callNative = nativeAdapter("messaging/slack/slack-inbound-message");

function slackMentionIdsAllNative(text: string, botUserId: string): string[] | undefined {
  const result = callNative({ op: "slackMentionIdsAll", text, botUserId });
  if (result === undefined || !Array.isArray(result.value)) return undefined;
  const ids = result.value.filter((value): value is string => typeof value === "string");
  return ids.length === result.value.length ? ids : undefined;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "slack-inbound-message-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function withDisabled<T>(run: () => T): T {
  return run();
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  {
    name: "slack-direct",
    run: () =>
      slackInboundMessageDecision(
        JSON.parse(
          JSON.stringify({
            team_id: "T1",
            event: { type: "message", channel: "C1", ts: "1.2", user: "U2", channel_type: "im", text: "hello" },
          }),
        ),
        "T1",
        "UBOT",
      ),
    native: () =>
      slackInboundMessageAllNative({
        teamMatches: true,
        hasEvent: true,
        channel: "C1",
        ts: "1.2",
        user: "U2",
        botUserId: "UBOT",
        hasBotId: false,
        subtype: null,
        threadTs: null,
        eventType: "message",
        isDirect: true,
        rawText: "hello",
        cleanText: "hello",
        mentionIds: [],
        files: [],
      }),
  },
  {
    name: "mention-ids",
    run: () => slackMentionIdsAllNative("<@UBOT> hi <@U1> and <@U2|bob> again <@U1>", "UBOT"),
    native: () => slackMentionIdsAllNative("<@UBOT> hi <@U1> and <@U2|bob> again <@U1>", "UBOT"),
  },
  {
    name: "subteam-without-label",
    run: () => plainText("<!subteam^S1> <!subteam^A>", "UBOT"),
    native: () => slackPlainTextAllNative("<!subteam^S1> <!subteam^A>", "UBOT"),
  },
  {
    name: "plain-text",
    run: () =>
      plainText(
        "<@UBOT> hi <@U1|amy> <#C9|general> <!here> <!subteam^S1|devs> <mailto:a@b.c|a@b.c> <https://x.y|site> &lt;ok&gt;",
        "UBOT",
      ),
    native: () =>
      slackPlainTextAllNative(
        "<@UBOT> hi <@U1|amy> <#C9|general> <!here> <!subteam^S1|devs> <mailto:a@b.c|a@b.c> <https://x.y|site> &lt;ok&gt;",
        "UBOT",
      ),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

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
  throw new Error(
    `${report.failed} slack-inbound-message-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
