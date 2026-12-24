import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { HostAnalyticsInput } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { readUsageReport, readUsageReportFromRows } from "../src/backend/database/usage-report";
import { readUsageReportInNativeProcess } from "../src/backend/database/usage-report-native";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/usage-report-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-usage-report.exe" : "openbot-usage-report",
);
const NOW = "2026-09-01T12:00:00.000Z";
const input: HostAnalyticsInput = {
  startDate: "2026-09-01",
  endDate: "2026-09-02",
  timeZone: "UTC",
};

function exists(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

mkdirSync(OUT, { recursive: true });
if (!exists(BINARY)) {
  const built = spawnSync(
    "cargo",
    [
      "build",
      "--release",
      "--manifest-path",
      resolve(import.meta.dirname, "../native/Cargo.toml"),
      "-p",
      "openbot-usage-report",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The usage report binary did not build.");
}

const root = await mkdtemp(join(tmpdir(), "openbot-usage-report-José ñ 😀-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));

database.connection
  .prepare(
    `INSERT INTO agent_usage_records
       (agent_id, record_id, session_id, turn_id, provider, model, occurred_at, tokens_json, estimated_cost_usd, rate_basis, recorded_at)
     VALUES ('agent-1', 'record-1', 'session-1', 'turn-1', 'codex', 'gpt-6-luna', ?, ?, NULL, NULL, ?)`,
  )
  .run(NOW, JSON.stringify({ uncachedInput: 1000, cachedInput: 200, cacheCreation: 0, output: 100 }), NOW);
database.connection
  .prepare(
    `INSERT INTO agent_usage_activity
       (agent_id, activity_id, session_id, turn_id, provider, model, kind, occurred_at)
     VALUES ('agent-1', ?, 'session-1', 'turn-1', 'codex', 'gpt-6-luna', ?, ?)`,
  )
  .run("turn:session-1:turn-1", "turn", NOW);
database.connection
  .prepare(
    `INSERT INTO agent_usage_activity
       (agent_id, activity_id, session_id, turn_id, provider, model, kind, occurred_at)
     VALUES ('agent-1', ?, 'session-1', 'turn-1', 'codex', 'gpt-6-luna', ?, ?)`,
  )
  .run("user:session-1:turn-1", "user", NOW);
database.connection
  .prepare(
    `INSERT INTO agent_usage_skill_loads
       (agent_id, load_id, session_id, turn_id, provider, model, skill, tokens, estimated_cost_usd, occurred_at)
     VALUES ('agent-1', 'load-1', 'session-1', 'turn-1', 'codex', 'gpt-6-luna', 'review', 300, NULL, ?)`,
  )
  .run(NOW);

const main = readUsageReport(database.connection, input);
const rows = await Effect.runPromise(
  readUsageReportInNativeProcess({ databasePath: join(root, "openbot.db"), nativePath: BINARY }, input),
);
const native = readUsageReportFromRows(rows, input);
assert.deepEqual(native, main, "the native report differs from the main-thread report");
database.close();

const report = {
  passed: true,
  range: [input.startDate, input.endDate],
  total: main.totals.processedTokens,
  sessions: main.totals.sessions,
  skills: main.skills?.length ?? 0,
};
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
