import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { UsageTokens } from "@openbot/contracts/ipc";
import type { UsageSample } from "../src/backend/database/agent-usage-types";
import { withTransaction } from "../src/backend/database/sqlite-transaction";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const out = resolve(import.meta.dirname, "../.openbot-build/agent-usage-counters-e2e");
const agentId = "counter-test";
const occurredAt = "2026-12-01T00:00:00.000Z";
const provider = "acp";
const model = "synthetic-model";
const basis = "Custom agent session cost report";

function counts(
  uncachedInput: number | null,
  cachedInput: number | null,
  cacheCreation: number | null,
  output: number | null,
): UsageTokens {
  return { uncachedInput, cachedInput, cacheCreation, output };
}

function exercise(database: OpenBotDatabase) {
  const db = database.connection;
  const { usage } = database;
  const record = (turnId: string, tokens: UsageTokens, options: Partial<UsageSample> = {}) => {
    const sample: UsageSample = {
      agentId,
      sessionId: "session",
      turnId,
      provider,
      model,
      counterId: "primary",
      baseline: false,
      occurredAt,
      tokens,
      ...options,
    };
    usage.record(sample);
    return sample;
  };
  const checkpoint = (counterId: string) =>
    db
      .prepare("SELECT tokens_json FROM agent_usage_checkpoints WHERE agent_id = ? AND counter_id = ?")
      .get(agentId, counterId)?.tokens_json;
  const records = (turnId: string) =>
    db
      .prepare(
        "SELECT tokens_json, estimated_cost_usd, rate_basis FROM agent_usage_records WHERE agent_id = ? AND turn_id = ? ORDER BY rowid",
      )
      .all(agentId, turnId)
      .map((row) => [row.tokens_json, row.estimated_cost_usd, row.rate_basis]);
  const zero = counts(0, 0, 0, 0);
  const start = counts(10, null, 3, 1);
  record("start", start, { baseline: true, previousTokens: counts(500, 500, 500, 500), reportedCost: 0.1 });
  assert.deepEqual(records("start"), []);
  assert.equal(checkpoint("primary"), JSON.stringify({ ...start, reportedCost: 0.1 }));

  const active = record("active", counts(14, 8, null, 2), { reportedCost: 0.3 });
  usage.record(active);
  assert.deepEqual(records("active"), [[JSON.stringify(counts(4, null, null, 1)), 0.3 - 0.1, basis]]);
  const digest = createHash("sha256")
    .update(JSON.stringify(["primary", "active", active.tokens, 0.3]))
    .digest("hex");
  assert.equal(
    db.prepare("SELECT record_id FROM agent_usage_records WHERE agent_id = ?").get(agentId)?.record_id,
    digest,
  );
  const high = JSON.stringify({ ...counts(14, 8, 3, 2), reportedCost: 0.3 });
  assert.equal(checkpoint("primary"), high);
  record("reset", counts(1, 1, 1, 0), { reportedCost: 0.1 });
  assert.deepEqual(records("reset"), [[JSON.stringify(zero), 0, basis]]);
  assert.equal(checkpoint("primary"), high);
  record("recovered", counts(20, 11, 4, 6), { baseline: true, reportedCost: 0.8 });
  assert.deepEqual(records("recovered"), [[JSON.stringify(counts(6, 3, 1, 4)), 0.8 - 0.3, basis]]);
  record("baseline", counts(21, 12, 5, 7), { reportedCost: null });
  assert.deepEqual(records("baseline"), []);
  assert.equal(checkpoint("primary"), JSON.stringify({ ...counts(21, 12, 5, 7), reportedCost: 0.8 }));

  record("previous", counts(7, 5, 9, 2), {
    counterId: "prev",
    previousTokens: counts(3, 6, null, 1),
    reportedCost: 10,
  });
  assert.deepEqual(records("previous"), [[JSON.stringify(counts(4, 0, null, 1)), null, null]]);
  assert.equal(checkpoint("prev"), JSON.stringify({ ...counts(7, 6, 9, 2), reportedCost: 10 }));
  const split = { counterId: "tokens", costCounterId: "cost" };
  record("late-cost", counts(1, 2, 3, 4), { ...split, reportedCost: 12 });
  assert.deepEqual(records("late-cost"), [[JSON.stringify(counts(1, 2, 3, 4)), null, null]]);
  assert.equal(checkpoint("tokens"), JSON.stringify(counts(1, 2, 3, 4)));
  assert.equal(checkpoint("cost"), JSON.stringify({ reportedCost: 12 }));
  record("later-cost", counts(1, 3, 3, 5), { ...split, reportedCost: 12.75 });
  assert.deepEqual(records("later-cost"), [[JSON.stringify(counts(0, 1, 0, 1)), 0.75, basis]]);
  record("absent", counts(2, 3, 3, 5), split);
  assert.deepEqual(records("absent"), [[JSON.stringify(counts(1, 0, 0, 0)), null, null]]);
  assert.equal(checkpoint("cost"), JSON.stringify({ reportedCost: 12.75 }));
  record("unpriced", counts(2, 3, 3, 5), { ...split, reportedCost: 12.75, zeroCostUnpriced: true });
  assert.deepEqual(records("unpriced"), [[JSON.stringify(zero), null, null]]);
  assert.deepEqual(usage.readTurnTotals(agentId, "unpriced", occurredAt), { tokens: 0, cachedInput: 0, costUsd: null });
  const exact = 0.12345678901234568;
  record("first-cost", zero, { counterId: "fresh", sessionId: "new", costCounterId: "separate", reportedCost: exact });
  assert.deepEqual(records("first-cost"), [[JSON.stringify(zero), exact, basis]]);
  assert.equal(checkpoint("separate"), JSON.stringify({ reportedCost: exact }));

  record("group", counts(1, 2, 3, 4), { counterId: "a", reportedCost: 0.1 });
  record("group", counts(5, null, 6, 2), { counterId: "b", reportedCost: 0.2 });
  record("group", counts(1, 0, 1, 1), { counterId: "c", model: "other", reportedCost: 0.3 });
  assert.deepEqual(usage.readTurn(agentId, "group", occurredAt), [
    { provider, model, tokens: counts(6, null, 9, 6) },
    { provider, model: "other", tokens: counts(1, 0, 1, 1) },
  ]);
  const totals = usage.readTurnTotals(agentId, "group", occurredAt);
  assert.deepEqual(totals, { tokens: 26, cachedInput: 2, costUsd: 0.1 + 0.2 + 0.3 });
  assert.equal(usage.readTurnTotals(agentId, "missing", occurredAt), null);
  assert.deepEqual(usage.readTurn(agentId, "missing", occurredAt), []);
  assert.throws(
    () =>
      withTransaction(db, () => {
        record("rollback", counts(1, 1, 1, 1), { counterId: "rollback", reportedCost: 2 });
        throw new Error("Abort usage transaction");
      }),
    /Abort usage transaction/,
  );
  assert.equal(checkpoint("rollback"), undefined);
  assert.deepEqual(records("rollback"), []);
  return { passed: true, activeRows: records("active").length, reset: records("reset"), totals, rolledBack: true };
}

await mkdir(out, { recursive: true });
const root = await mkdtemp(join(out, "fixture-"));
const database = new OpenBotDatabase(root);
try {
  await runCauseEffect(database.initialize());
  const report = exercise(database);
  await writeFile(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
} finally {
  database.close();
  await rm(root, { recursive: true, force: true });
}
