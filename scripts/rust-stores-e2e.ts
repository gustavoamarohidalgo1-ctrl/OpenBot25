import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import * as agents from "./rust-stores/agents";
import * as agentThreads from "./rust-stores/agentThreads";
import * as channels from "./rust-stores/channels";
import * as conversation from "./rust-stores/conversation";
import * as history from "./rust-stores/history";
import * as mailbox from "./rust-stores/mailbox";
import * as memories from "./rust-stores/memories";
import * as reading from "./rust-stores/reading";
import {
  type AcceptedChanges,
  Recorder,
  type Scenario,
  type ScenarioContext,
  stepName,
  withOwnLabels,
} from "./rust-stores/recorder";
import * as routines from "./rust-stores/routines";

interface Group<Stores> {
  readonly scenario: Scenario<Stores>;
  readonly stores: (database: OpenBotDatabase) => Stores;
  readonly accepted?: AcceptedChanges<ScenarioContext<Stores>>;
}

interface Recording {
  readonly text: string;
  readonly acceptedSteps: ReadonlySet<string>;
}

const FIXTURES = resolve(import.meta.dirname, "fixtures/rust-stores");
const OUT = resolve(import.meta.dirname, "../.openbot-build/rust-stores-e2e");

async function record<Stores>({ scenario, stores, accepted = {} }: Group<Stores>): Promise<Recording> {
  const directory = mkdtempSync(join(tmpdir(), "openbot-rust-stores-"));
  const database = new OpenBotDatabase(directory);
  try {
    await Effect.runPromise(database.initialize());
    const recorder = new Recorder(directory);
    const context = { database, stores: stores(database), step: recorder.step };
    await scenario(context);
    recorder.dump(database);
    for (const { check } of Object.values(accepted)) await check(context);
    const acceptedSteps = new Set(Object.values(accepted).flatMap(({ steps }) => steps));
    return { text: recorder.text(), acceptedSteps };
  } finally {
    database.close();
    rmSync(directory, { recursive: true, force: true });
  }
}

const groups: Readonly<Record<string, () => Promise<Recording>>> = {
  agents: () => record(agents),
  agentThreads: () => record(agentThreads),
  channels: () => record(channels),
  history: () => record(history),
  conversation: () => record(conversation),
  mailbox: () => record(mailbox),
  memories: () => record(memories),
  reading: () => record(reading),
  routines: () => record(routines),
};

function comparedLines(lines: readonly string[], acceptedSteps: ReadonlySet<string>): readonly string[] {
  if (acceptedSteps.size === 0) return lines;
  return withOwnLabels(lines.filter((line) => !acceptedSteps.has(stepName(line))));
}

const wanted = process.argv.slice(2);
mkdirSync(OUT, { recursive: true });
const results = [];
for (const [name, run] of Object.entries(groups)) {
  if (wanted.length > 0 && !wanted.includes(name)) continue;
  const { text, acceptedSteps } = await run();
  writeFileSync(join(OUT, `${name}.txt`), text);
  const actual = comparedLines(text.split("\n"), acceptedSteps);
  const expected = comparedLines(readFileSync(join(FIXTURES, `${name}.txt`), "utf8").split("\n"), acceptedSteps);
  const line = expected.findIndex((entry, index) => entry !== actual[index]);
  const passed = line < 0 && actual.length === expected.length;
  results.push({
    name,
    passed,
    lines: actual.length,
    ...(acceptedSteps.size > 0 ? { acceptedSteps: [...acceptedSteps] } : {}),
    ...(passed ? {} : { line: line + 1, expected: expected[line], actual: actual[line] }),
  });
}
const report = { passed: results.length > 0 && results.every(({ passed }) => passed), results };
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
if (!report.passed) process.exit(1);
