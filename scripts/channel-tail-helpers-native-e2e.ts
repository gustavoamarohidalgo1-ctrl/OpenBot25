import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import { bridgeValue } from "../src/backend/rust-backend";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "without-folders": {
    id: "ch-1",
    name: "Team"
  },
  "handoff-author": "agent:a-9",
  "routing-failure-backend": "The lead's model is busy now. Try again in a few minutes, or choose a member.",
  "routing-failure-profile": "The channel lead could not route this message. Choose a member or try again.",
  "holds-key": true,
  "holds-key-short": false,
  "holds-key-embedded": false,
  "holds-key-dot": false,
  active: true,
  "active-done": false,
  "late-result-id": "channel-result-asg-1-revision-2-late-turn-7"
};

const channelRule = (op: string, fields: Record<string, unknown>) => bridgeValue({ op: `channelLogic.${op}`, ...fields });
const failureText = (hasProfileKey: boolean, message: string) =>
  channelRule("routingFailureText", {
    isError: true,
    isFixed: true,
    hasProfileKey,
    hasBackendKey: !hasProfileKey,
    message,
    leadFailedText: sourceText("error.backend.channelLeadFailed"),
  });
const holdsKey = (text: string, value: string) => channelRule("holdsKeyToken", { text, value, minLength: 8 });

const cases = [
  { name: "without-folders", run: () => channelRule("withoutFolders", { channel: { id: "ch-1", name: "Team", folders: ["f1"] } }) },
  { name: "handoff-author", run: () => channelRule("handoffAuthorId", { prefix: "agent:", agentId: "a-9" }) },
  { name: "routing-failure-backend", run: () => failureText(false, sourceText("error.backend.channelLeadBusy")) },
  { name: "routing-failure-profile", run: () => failureText(true, "profile text") },
  { name: "holds-key", run: () => holdsKey("the key abcdefgh1234 here", "abcdefgh1234") },
  { name: "holds-key-short", run: () => holdsKey("abcdefgh1234", "abcd") },
  { name: "holds-key-embedded", run: () => holdsKey("xabcdefgh1234", "abcdefgh1234") },
  { name: "holds-key-dot", run: () => holdsKey("see abcdefgh1234.end", "abcdefgh1234") },
  { name: "active", run: () => channelRule("activeAssignment", { state: "queued" }) },
  { name: "active-done", run: () => channelRule("activeAssignment", { state: "completed" }) },
  { name: "late-result-id", run: () => channelRule("lateResultId", { resultId: "channel-result-asg-1-revision-2", turnId: "turn-7" }) },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "channel-tail-helpers-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} channel-tail-helpers-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
