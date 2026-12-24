import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const acpAgentCheckOps = nativeInlineAdapter("acp-agent-check", "openbot_native_acp_agent_check_v1").required;
const grokClientOps = nativeInlineAdapter("grok-client", "openbot_native_grok_client_v1").required;
const { openBotPostsNative } = nativeAdapter("messaging/whatsapp/whatsapp-loop-guard").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-six-native-e2e");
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

push(results, "grok-account", grokClientOps.grokAccountNative("ada@example.com", 254), { email: "ada@example.com" });
push(results, "grok-account-long", grokClientOps.grokAccountNative("ada@example.com", 3), { email: null });
push(results, "grok-account-none", grokClientOps.grokAccountNative(null, 254), { email: null });

push(
  results,
  "feedback-daily-null",
  acpAgentCheckOps.feedbackLimitedNextNative({ daily: true, retryAfterSeconds: null }),
  "OpenBot did not send it, because this account sent the most reports that OpenBot takes in one day. It can send reports again tomorrow (UTC). Tell the user this in one sentence, and give them this link to the same text on GitHub, to check and submit. Do not call send_feedback again before then, and do not send it another way.",
);
push(
  results,
  "feedback-minutes",
  acpAgentCheckOps.feedbackLimitedNextNative({ daily: false, retryAfterSeconds: 300 }),
  "OpenBot did not send it, because this account sent too many reports in the last minute. It can send reports again in about 5 minutes. Tell the user this in one sentence, and give them this link to the same text on GitHub, to check and submit. Do not call send_feedback again before then, and do not send it another way.",
);
push(
  results,
  "feedback-hours",
  acpAgentCheckOps.feedbackLimitedNextNative({ daily: false, retryAfterSeconds: 7200 }),
  "OpenBot did not send it, because this account sent too many reports in the last minute. It can send reports again in about 2 hours. Tell the user this in one sentence, and give them this link to the same text on GitHub, to check and submit. Do not call send_feedback again before then, and do not send it another way.",
);

push(results, "open-bot-posts", openBotPostsNative(["post one", "post two"], ["\n\nMENU"]), {
  posts: ["post one", "post two"],
  menus: ["\n\nMENU"],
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
  throw new Error(`${report.failed} misc sweep six case(s) differ. See ${join(outDir, "report.json")}`);
}
