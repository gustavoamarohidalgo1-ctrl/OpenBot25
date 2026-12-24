import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { ROUTINE_MISSED_COUNT_LIMIT, type RoutineMissedPolicy, type RoutineSchedule } from "@openbot/contracts/ipc";
import { nextValidRoutineOccurrence } from "@openbot/team-client/routine-schedule";
import { Effect } from "effect";
import { AgentRoutineStore } from "../src/backend/agent-routine-store";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const directory = join(import.meta.dir, "..", ".openbot-build", "routine-catch-up-e2e");
await mkdir(directory, { recursive: true });
const root = await mkdtemp(join(directory, "sample-"));
const database = new OpenBotDatabase(root);
const results: { name: string; count: number; next: string; until: string | null }[] = [];
const epoch = new Date("2026-01-01T00:00:00.000Z");
const interval: RoutineSchedule = { kind: "interval", amount: 5, unit: "minutes", anchorAt: epoch.toISOString() };
const cap = ROUTINE_MISSED_COUNT_LIMIT + 1;
try {
  await Effect.runPromise(database.initialize());
  const store = new AgentRoutineStore(database);
  function check(
    name: string,
    schedule: RoutineSchedule,
    missedPolicy: RoutineMissedPolicy,
    total: number,
    timezone = "UTC",
    start = epoch,
  ) {
    const agentId = name;
    const first = store.create(
      { agentId, name, active: true, instruction: "Check the local schedule.", timezone, schedule, missedPolicy },
      start,
    );
    const routineId = first.id;
    const due = new Date(first.trigger.nextRunAt);
    const occurrences = [due];
    let cursor = due;
    for (let step = 0; step < total; step++) {
      cursor = nextValidRoutineOccurrence(schedule, timezone, cursor);
      occurrences.push(cursor);
    }
    const now = occurrences[total - 1];
    assert.ok(now);
    const read = () => store.get(agentId, routineId)?.trigger.nextRunAt;
    const rows = () => store.listRuns(agentId, routineId, 50, true);
    store.skipMissed(now, { since: due, until: now });
    assert.equal(read(), due.toISOString());
    assert.deepEqual(rows(), []);
    store.skipMissed(now);
    const skipped = total - (missedPolicy === "run-once" ? 1 : 0);
    const next = occurrences[skipped]?.toISOString();
    assert.ok(next);
    assert.equal(read(), next);
    const count = Math.min(skipped, cap);
    const until = skipped > 1 ? (occurrences[skipped - 1]?.toISOString() ?? null) : null;
    const saved = rows();
    assert.equal(saved.length, count ? 1 : 0);
    if (count) {
      const [row] = saved;
      assert.ok(row);
      assert.equal(row.status, "cancelled");
      assert.equal(row.scheduledFor, due.toISOString());
      assert.deepEqual(row.missed, { count, until });
    }
    store.skipMissed(now);
    assert.equal(read(), next);
    assert.deepEqual(rows(), saved);
    results.push({ name, count, next, until });
    store.update({ agentId, routineId, active: false }, now);
  }
  check("single", interval, "run-once", 1);
  check("short", interval, "skip", 4);
  check("exact limit", interval, "run-once", cap);
  check("over limit", interval, "run-once", cap + 1);
  check("long interval", interval, "skip", 20000);
  check(
    "hourly over limit",
    { kind: "hourly", minute: 15 },
    "run-once",
    cap + 55,
    "America/New_York",
    new Date("2026-10-19T06:04:00Z"),
  );
  check("spring gap", { kind: "daily", time: "02:30" }, "skip", 5, "Europe/Berlin", new Date("2026-03-26T22:15:00Z"));
  check(
    "autumn overlap",
    { kind: "daily", time: "01:30" },
    "run-once",
    4,
    "America/New_York",
    new Date("2026-10-31T00:00:00Z"),
  );
  database.close();
  await Effect.runPromise(database.initialize());
  const reopened = new AgentRoutineStore(database);
  for (const { name, next } of results) assert.equal(reopened.list(name)[0]?.trigger.nextRunAt, next);
  await writeFile(join(directory, "report.json"), JSON.stringify({ passed: true, results }, null, 2));
} finally {
  database.close();
  await rm(root, { recursive: true, force: true });
}
