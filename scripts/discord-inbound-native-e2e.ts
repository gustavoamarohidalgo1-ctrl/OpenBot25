import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { Schema } from "effect";
import { nativeAdapter } from "../src/backend/native-request";

const discordEventsOps = nativeAdapter("messaging/discord/discord-events").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "discord-inbound-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): Schema.Json | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
const native = parseNative(
  discordEventsOps.discordInboundMessageNative({
    message: { channelId: "c1", id: "m1", authorId: "u1", authorRoleIds: ["r1"] },
    reply: { authorIsBot: true, rootId: null, messageId: "m0" },
    quote: null,
    text: "hello",
    mentionedUserIds: ["u2"],
    files: [],
    quoteText: null,
    quoteMentions: [],
  }),
);
results.push({
  name: "discord-inbound",
  pass:
    isDynamicRecord(native) &&
    native.dedupKey === "c1:m1" &&
    native.threadKey === "m0" &&
    native.text === "hello" &&
    native.replyTo === null,
  nativeUsed: native !== undefined,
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
  throw new Error(`${report.failed} discord inbound case(s) differ. See ${join(outDir, "report.json")}`);
}
