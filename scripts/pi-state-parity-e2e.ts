import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { createPiAgentClient, type PiProviderOptions } from "../src/backend/pi-daemon-client";
import { PI_DAEMON_DEATH, PI_DAEMON_FROZEN, PI_SCENARIOS, PI_STOP_WHILE_SAVING } from "./provider-fakes/pi-scenarios";
import { runPiScenario } from "./provider-fakes/pi-session";

interface RecordedCase {
  typescript: unknown;
  rust?: unknown;
  reason?: string;
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/pi-state-parity-e2e");
const FIXTURE = resolve(import.meta.dirname, "fixtures/pi-client-cases.json");
const FAST_LIMITS: PiProviderOptions = { stallMs: 600, idleReleaseMs: 300 };
const only = process.argv[2];

const recorded: Record<string, RecordedCase> = JSON.parse(await readFile(FIXTURE, "utf8"));
const scenarios = PI_SCENARIOS.filter(({ name }) => !only || name.includes(only));
if (!only) assert.deepEqual(Object.keys(recorded).sort(), scenarios.map(({ name }) => name).sort());

const results: { scenario: string; same: boolean; reason?: string; error?: string; actual?: unknown }[] = [];
for (const scenario of scenarios) {
  const entry = recorded[scenario.name];
  try {
    const actual = await runPiScenario(scenario, createPiAgentClient, (cli, options) =>
      createPiAgentClient(cli, { ...options, ...FAST_LIMITS }),
    );
    let same = true;
    try {
      assert.deepEqual(actual, entry?.rust ?? entry?.typescript);
    } catch {
      same = false;
    }
    results.push({ scenario: scenario.name, same, reason: entry?.reason, ...(same ? {} : { actual }) });
  } catch (error) {
    results.push({ scenario: scenario.name, same: false, error: String(error) });
  }
}

const daemonDeath = await runPiScenario(PI_DAEMON_DEATH, createPiAgentClient, createPiAgentClient);
const daemonFrozen = await runPiScenario(PI_DAEMON_FROZEN, createPiAgentClient, createPiAgentClient);
const stopWhileSaving = await runPiScenario(PI_STOP_WHILE_SAVING, createPiAgentClient, createPiAgentClient);

process.env.OPENBOT_PI_DAEMON_DISABLED = "1";
assert.throws(() => createPiAgentClient({ executable: "/no-pi", version: "1" }, {}), {
  message: "Native operation is unavailable.",
});
delete process.env.OPENBOT_PI_DAEMON_DISABLED;

const failed = results.filter(({ same }) => !same).map(({ scenario }) => scenario);
const report = {
  ok: failed.length === 0,
  scenarios: results.length,
  sameAsTypeScript: results.filter(({ same, reason }) => same && !reason).length,
  correctedByRust: results.filter(({ same, reason }) => same && reason).length,
  missingDaemonRefused: true,
  daemonDeath,
  daemonFrozen,
  stopWhileSaving,
  failed,
  results,
};
await mkdir(OUT, { recursive: true });
await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ...report, results: undefined }, null, 2)}\n`);
process.exit(report.ok ? 0 : 1);
