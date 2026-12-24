import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import * as contracts from "@openbot/contracts/ipc";
import { rustRules } from "../src/backend/rust-logic";
import { chatOutput } from "../src/backend/workflows/chat-output";

interface RuleCase {
  readonly name: string;
  readonly input: object;
  readonly expected: unknown;
}

interface ChatCase {
  readonly name: string;
  readonly operation: "discordOutput" | "telegramOutput";
  readonly node: contracts.WorkflowNode;
  readonly input: string;
  readonly trigger: { readonly connectionId: string } | null;
  readonly expected: object;
}

interface RecordedCases {
  readonly activity: readonly RuleCase[];
  readonly chat: readonly ChatCase[];
  readonly post: readonly RuleCase[];
  readonly wait: readonly RuleCase[];
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly detail?: string;
}

const outDir = join(import.meta.dirname, "..", ".openbot-build", "crm-workflows-rules-native-e2e");
const recorded: RecordedCases = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "crm-workflows-rules-cases.json"), "utf8"),
);
const rules = rustRules("crmWorkflowRules");
const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

function checkRule(rule: string, cases: readonly RuleCase[]): void {
  for (const { name, input, expected } of cases)
    check(`${rule}: ${name}`, () => assert.deepStrictEqual(rules(rule, input), expected));
}

function chatResult({ operation, node, input, trigger }: ChatCase): object {
  if (operation === "discordOutput")
    return chatOutput(node, input, trigger, {
      operation,
      useOrigin: contracts.WORKFLOW_DISCORD_TRIGGER_SERVER,
      actions: contracts.WORKFLOW_DISCORD_ACTIONS,
      emojiValues: contracts.WORKFLOW_DISCORD_EMOJI,
      previous: () => undefined,
    });
  return chatOutput(node, input, trigger, {
    operation,
    useOrigin: contracts.WORKFLOW_TELEGRAM_TRIGGER_CHAT,
    actions: contracts.WORKFLOW_TELEGRAM_ACTIONS,
    emojiValues: contracts.WORKFLOW_TELEGRAM_EMOJI,
    previous: () => undefined,
  });
}

function checkChatOutput(): void {
  process.env.OPENBOT_DISCORD_MATCHING_DISABLED = "1";
  process.env.OPENBOT_TELEGRAM_MATCHING_DISABLED = "1";
  for (const entry of recorded.chat)
    check(`chatOutput: ${entry.name}`, () => assert.deepStrictEqual(chatResult(entry), entry.expected));
  delete process.env.OPENBOT_DISCORD_MATCHING_DISABLED;
  delete process.env.OPENBOT_TELEGRAM_MATCHING_DISABLED;
}

checkRule("activityEntries", recorded.activity);
checkRule("postOutcome", recorded.post);
checkRule("teammateWait", recorded.wait);
checkChatOutput();

const failed = results.filter((result) => !result.pass);
mkdirSync(outDir, { recursive: true });
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ passed: results.length - failed.length, failed: failed.length, results }, null, 2)}\n`,
);
for (const result of failed) console.error(`${result.name}: ${result.detail}`);
console.log(`crm-workflows rules: ${results.length - failed.length}/${results.length} passed`);
if (failed.length > 0 || results.length === 0) process.exitCode = 1;
