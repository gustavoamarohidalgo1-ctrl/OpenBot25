import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { createClaudeAgentClient } from "../src/backend/claude-daemon-client";
import {
  type ClaudeCaseRecord,
  claudeCaseNames,
  correctedClaudeCaseNames,
  partOf,
  RECORD_PARTS,
  recordClaudeCase,
  unpackClaudeCase,
  withLaunchChanges,
} from "./claude-client-cases";

const OUT = resolve(import.meta.dirname, "../.openbot-build/claude-client-cases-e2e");
const FIXTURES = resolve(import.meta.dirname, "fixtures/claude-client-cases.json");
const CORRECTED_ANSWERS: Record<string, { text: string; status: string }> = {
  streamEnd: { text: "about to end", status: "failed" },
  halfEmoji: { text: "half \ufffd end", status: "completed" },
};

function firstDifference(actual: ClaudeCaseRecord, expected: ClaudeCaseRecord): string | null {
  for (const part of RECORD_PARTS) {
    const [given, wanted] = [partOf(actual, part), partOf(expected, part)];
    for (let index = 0; index < Math.max(given.length, wanted.length); index += 1) {
      try {
        assert.deepEqual(given[index], wanted[index]);
      } catch {
        return `${part}[${index}]: ${JSON.stringify(given[index])} is not ${JSON.stringify(wanted[index])}`;
      }
    }
  }
  return null;
}

const fixtures: unknown = JSON.parse(await readFile(FIXTURES, "utf8"));
assert.ok(isDynamicRecord(fixtures) && isDynamicRecord(fixtures.cases));
assert.deepEqual(Object.keys(fixtures.cases), claudeCaseNames);
const chosen = process.argv.slice(2);
const isChosen = (name: string) => !chosen.length || chosen.includes(name);
const base = await recordClaudeCase("plainAnswer", createClaudeAgentClient);
const compared: Record<string, number> = {};
const differences: Record<string, string> = {};

for (const name of claudeCaseNames.filter(isChosen)) {
  const recorded = name === "plainAnswer" ? base : await recordClaudeCase(name, createClaudeAgentClient);
  const record = name === "plainAnswer" ? recorded : withLaunchChanges(recorded, base);
  const difference = firstDifference(record, unpackClaudeCase(fixtures, name));
  if (difference) differences[name] = difference;
  compared[name] = RECORD_PARTS.reduce((sum, part) => sum + partOf(record, part).length, 0);
}

for (const name of correctedClaudeCaseNames.filter(isChosen)) {
  const notifications = partOf(await recordClaudeCase(name, createClaudeAgentClient), "notifications");
  const text = JSON.stringify(notifications);
  const answer = CORRECTED_ANSWERS[name];
  const ends = answer && text.includes(JSON.stringify(answer.text)) && text.includes(`"status":"${answer.status}"}`);
  if (!ends) differences[name] = `The turn does not end: ${text}`;
  compared[name] = notifications.length;
}

if (isChosen("missingDaemon")) {
  process.env.OPENBOT_CLAUDE_DAEMON_DISABLED = "1";
  const record = await recordClaudeCase("plainAnswer", createClaudeAgentClient).then(JSON.stringify, String);
  delete process.env.OPENBOT_CLAUDE_DAEMON_DISABLED;
  if (record !== "Error: Native operation is unavailable.") differences.missingDaemon = record;
  compared.missingDaemon = 1;
}

const report = {
  ok: Object.keys(differences).length === 0,
  cases: Object.keys(compared).length,
  comparedEntries: Object.values(compared).reduce((sum, count) => sum + count, 0),
  differences,
  compared,
};
await mkdir(OUT, { recursive: true });
await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ...report, compared: undefined })}\n`);
process.exit(report.ok ? 0 : 1);
