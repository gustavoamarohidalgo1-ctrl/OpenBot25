import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSummary, Channel } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { channelDraftChange } from "../src/backend/channel-management";
import { rustRules } from "../src/backend/rust-logic";

type SummaryStep = { action: "accept" | "invalid" } | { action: "shorten"; prompt: string };

interface RepeatedText {
  readonly unit: string;
  readonly count: number;
}

interface TextDigest {
  readonly length: number;
  readonly sha256: string;
}

interface SummaryCase {
  readonly name: string;
  readonly summary: string;
  readonly messages: string;
  readonly answers: readonly RepeatedText[];
  readonly prompts: readonly TextDigest[];
  readonly outcome: "accept" | "invalid";
}

interface DraftCase {
  readonly name: string;
  readonly channel: Channel;
  readonly tool: string;
  readonly args: DynamicRecord;
  readonly agents: readonly AgentSummary[];
  readonly expected: { readonly draft?: unknown; readonly error?: string };
}

interface ReplayCase {
  readonly name: string;
  readonly eventType: string;
  readonly record: DynamicRecord | null;
  readonly expected: unknown;
}

interface Fixture {
  readonly summary: readonly SummaryCase[];
  readonly drafts: readonly DraftCase[];
  readonly replay: readonly ReplayCase[];
}

const rules = rustRules("historyRules");
const outDir = join(import.meta.dirname, "..", ".openbot-build", "history-rules-native-e2e");
const fixture: Fixture = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "history-rules-cases.json"), "utf8"),
);
const results: { name: string; pass: boolean; detail?: string }[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false, detail: error instanceof Error ? error.message : String(error) });
  }
}

const digest = (text: string): TextDigest => ({
  length: text.length,
  sha256: createHash("sha256").update(text).digest("hex"),
});

function summarize(entry: SummaryCase) {
  const answers = entry.answers.map(({ unit, count }) => unit.repeat(count));
  const prompts = [digest(rules("summaryPrompt", { summary: entry.summary, messages: entry.messages }))];
  let step = rules<SummaryStep>("summaryStep", { text: answers[0] ?? "", shortened: false });
  if (step.action === "shorten") {
    prompts.push(digest(step.prompt));
    step = rules<SummaryStep>("summaryStep", { text: answers[1] ?? "", shortened: true });
  }
  return { prompts, outcome: step.action };
}

function draft(entry: DraftCase) {
  try {
    const change = channelDraftChange(
      entry.channel,
      entry.tool,
      entry.args,
      "caller",
      entry.agents,
      { level: () => "chat" },
      new Set(),
    );
    return { draft: change.draft };
  } catch (error) {
    return { error: error instanceof Error ? error.message : String(error) };
  }
}

for (const entry of fixture.summary)
  check(`summary:${entry.name}`, () =>
    assert.deepStrictEqual(summarize(entry), { prompts: entry.prompts, outcome: entry.outcome }),
  );
for (const entry of fixture.drafts)
  check(`draft:${entry.name}`, () => assert.deepStrictEqual(draft(entry), entry.expected));
for (const entry of fixture.replay)
  check(`replay:${entry.name}`, () =>
    assert.deepStrictEqual(
      rules("replaySessionEvent", {
        eventType: entry.eventType,
        sessionIds: entry.record?.sessionIds,
        sessionId: entry.record?.sessionId,
        model: entry.record?.model,
        effort: entry.record?.effort,
      }),
      entry.expected,
    ),
  );

const failed = results.filter((result) => !result.pass).length;
mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "report.json"), `${JSON.stringify({ total: results.length, failed, results }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) process.exitCode = 1;
