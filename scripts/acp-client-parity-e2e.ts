import { mkdir, readFile, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { createAcpAgentClient } from "../src/backend/acp-daemon-client";
import { canRunAcpCases } from "./acp-client-case-list";
import { runAcpCases } from "./acp-client-cases";

interface RecordedCase {
  readonly events: readonly number[];
  readonly agent: readonly number[];
  readonly files: readonly string[];
}

interface Recording {
  readonly cases: Readonly<Record<string, RecordedCase>>;
  readonly corrections: Readonly<Record<string, RecordedCase & { readonly reason: string }>>;
  readonly lines: readonly unknown[];
}

const OUTPUT = resolve(import.meta.dirname, "../.openbot-build");

async function main(): Promise<void> {
  if (!canRunAcpCases()) {
    console.log("The ACP client cases need a Node.js program on the PATH and do not run on Windows.");
    return;
  }
  const recording: Recording = JSON.parse(
    await readFile(resolve(import.meta.dirname, "fixtures/acp-client-cases.json"), "utf8"),
  );
  const names = process.argv.slice(2);
  const wanted = new Set(names.length > 0 ? names : Object.keys(recording.cases));
  const read = (list: readonly number[]) => list.map((index) => recording.lines[index]);
  const results = await runAcpCases(createAcpAgentClient, resolve(OUTPUT, "acp-client-parity"), names.length > 0 ? wanted : null);
  const differences: DynamicRecord[] = [];
  for (const name of new Set([...wanted, ...Object.keys(results)])) {
    const recorded = recording.corrections[name] ?? recording.cases[name];
    const expected = recorded && { events: read(recorded.events), agent: read(recorded.agent), files: recorded.files };
    if (!isDeepStrictEqual(results[name], expected)) differences.push({ name, expected, actual: results[name] });
  }
  const report = {
    cases: wanted.size,
    equal: wanted.size - differences.length,
    corrections: Object.fromEntries(Object.entries(recording.corrections).map(([name, { reason }]) => [name, reason])),
    differences,
  };
  await mkdir(OUTPUT, { recursive: true });
  await writeFile(resolve(OUTPUT, "acp-client-parity.json"), `${JSON.stringify(report, null, 2)}\n`);
  console.log(`${report.equal} of ${report.cases} ACP client cases are equal to the recorded answers.`);
  for (const { name } of differences) console.error(`Different: ${String(name)}`);
  if (differences.length > 0) process.exitCode = 1;
}

await main();
process.exit();
