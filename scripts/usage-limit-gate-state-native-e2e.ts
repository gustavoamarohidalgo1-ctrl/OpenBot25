import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { agentProviderAccount, providerForAgent } from "../src/backend/agent/thread-items";
import { UsageLimitGate, type UsageLimitKey } from "../src/backend/agent/usage-limit-gate";
import { AgentStore } from "../src/backend/agent-store";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "usage-limit-gate-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "usageLimitGate.create" });
const instance = created.instance;
call<null>({ op: "usageLimitGate.triesSet", instance, agentId: "agent-1", key: "codex\u0000\u0000m1" });
call<null>({ op: "usageLimitGate.triesSet", instance, agentId: "agent-2", key: "codex\u0000\u0000m1" });
assert.equal(
  call<string | null>({ op: "usageLimitGate.triesGet", instance, agentId: "agent-1" }),
  "codex\u0000\u0000m1",
);
assert.deepEqual(call<Array<[string, string]>>({ op: "usageLimitGate.triesEntries", instance }), [
  ["agent-1", "codex\u0000\u0000m1"],
  ["agent-2", "codex\u0000\u0000m1"],
]);
call<null>({ op: "usageLimitGate.triesDeleteIfEquals", instance, agentId: "agent-1", key: "other" });
assert.deepEqual(call<Array<[string, string]>>({ op: "usageLimitGate.triesEntries", instance }), [
  ["agent-1", "codex\u0000\u0000m1"],
  ["agent-2", "codex\u0000\u0000m1"],
]);
call<null>({ op: "usageLimitGate.triesDeleteMatchingValue", instance, key: "codex\u0000\u0000m1" });
assert.deepEqual(call<Array<[string, string]>>({ op: "usageLimitGate.triesEntries", instance }), []);
call<null>({ op: "usageLimitGate.triesSet", instance, agentId: "agent-3", key: "k3" });
call<null>({ op: "usageLimitGate.triesClear", instance });
assert.equal(call<string | null>({ op: "usageLimitGate.triesGet", instance, agentId: "agent-3" }), null);
call<null>({ op: "usageLimitGate.readReleasedSet", instance, key: "codex\u0000\u0000m1", value: 1234 });
call<null>({ op: "usageLimitGate.readReleasedSet", instance, key: "claude\u0000\u0000m1", value: 5678 });
assert.equal(call<number | null>({ op: "usageLimitGate.readReleasedGet", instance, key: "codex\u0000\u0000m1" }), 1234);
call<null>({ op: "usageLimitGate.readReleasedDeleteStarting", instance, prefix: "codex\u0000" });
assert.equal(call<number | null>({ op: "usageLimitGate.readReleasedGet", instance, key: "codex\u0000\u0000m1" }), null);
assert.equal(
  call<number | null>({ op: "usageLimitGate.readReleasedGet", instance, key: "claude\u0000\u0000m1" }),
  5678,
);
call<null>({ op: "usageLimitGate.readReleasedDelete", instance, key: "claude\u0000\u0000m1" });
assert.equal(
  call<number | null>({ op: "usageLimitGate.readReleasedGet", instance, key: "claude\u0000\u0000m1" }),
  null,
);
call<null>({ op: "usageLimitGate.readReleasedSet", instance, key: "k", value: 1 });
call<null>({ op: "usageLimitGate.readReleasedClear", instance });
assert.equal(call<number | null>({ op: "usageLimitGate.readReleasedGet", instance, key: "k" }), null);
call<null>({ op: "usageLimitGate.seenAdd", instance, key: "seen-key" });
assert.equal(call<boolean>({ op: "usageLimitGate.seenHas", instance, key: "seen-key" }), true);
call<null>({ op: "usageLimitGate.seenClear", instance });
assert.equal(call<boolean>({ op: "usageLimitGate.seenHas", instance, key: "seen-key" }), false);
call<null>({ op: "usageLimitGate.announcedAdd", instance, provider: "codex" });
assert.equal(call<boolean>({ op: "usageLimitGate.announcedHas", instance, provider: "codex" }), true);
call<null>({ op: "usageLimitGate.announcedDelete", instance, provider: "codex" });
assert.equal(call<boolean>({ op: "usageLimitGate.announcedHas", instance, provider: "codex" }), false);
call<null>({ op: "usageLimitGate.announcedAdd", instance, provider: "claude" });
call<null>({ op: "usageLimitGate.announcedClear", instance });
assert.equal(call<boolean>({ op: "usageLimitGate.announcedHas", instance, provider: "claude" }), false);
const failure = {
  op: "usageLimitGate.failed",
  instance,
  provider: "claude",
  accountId: "one",
  model: "primary",
  agentId: "agent",
  nowMs: 1_000_000,
  resetDelayMs: null,
  spent: false,
  refused: true,
  notOffered: false,
  unlicensed: false,
  usageLimit: false,
};
const key = "claude\u0000one\u0000primary";
assert.deepEqual(call(failure), { key, delayMs: 600_000 });
assert.deepEqual(call({ ...failure, nowMs: 1_001_000 }), { key, delayMs: 600_000 });
assert.equal(call({ op: "usageLimitGate.failureDelay", instance, key, nowMs: 1_601_000 }), null);
const release = { op: "usageLimitGate.releaseFailure", instance, key, coversAccount: true, limited: [] };
call(release);
assert.deepEqual(call({ ...failure, nowMs: 1_602_000 }), { key, delayMs: 1_200_000 });
call({ ...failure, accountId: "one-extra" });
call({ ...failure, provider: "codex" });
const recover = { op: "usageLimitGate.recoverAccount", instance, provider: "claude", accountId: "one" };
assert.deepEqual(call({ ...recover, credentialsChanged: true }), [key]);
call(release);
assert.deepEqual(call({ ...failure, nowMs: 1_603_000 }), { key, delayMs: 600_000 });
assert.deepEqual(call({ op: "usageLimitGate.failedModels", instance, count: 2 }), [
  { provider: "claude", model: "primary", providerAccountId: "one-extra" },
  { provider: "codex", model: "primary", providerAccountId: "one" },
]);
const reached = {
  op: "usageLimitGate.reached",
  instance,
  key,
  nowMs: 1_000_000,
  resetsAt: 1200,
  previous: null,
  resetFromUsage: false,
  readBlind: false,
};
call({ op: "usageLimitGate.readReleasedSet", instance, key, value: 1100 });
assert.deepEqual(call(reached), { resetsAt: 1200, resetFromUsage: false, readBlind: true });
assert.deepEqual(call(reached), { resetsAt: 1200, resetFromUsage: false, readBlind: false });
call<null>({ op: "usageLimitGate.drop", instance });

const root = await mkdtemp(join(out, "profile-"));
const database = new OpenBotDatabase(join(root, "state"));
const store = new AgentStore(join(root, "state"), join(root, "home"), database);
const released: UsageLimitKey[] = [];
const drained: string[] = [];
let accountWide = true;
const gate = new UsageLimitGate({
  store,
  hooks: {
    emit: () => undefined,
    emitRuntimeSnapshot: () => undefined,
    scheduleDrain: (id) => drained.push(id),
    readUsage: () => Effect.succeed(null),
    held: () => Effect.void,
    waits: () => false,
    released: (limit) =>
      Effect.sync(() => {
        released.push(limit);
      }),
    signInCoversAccount: () => accountWide,
  },
});
try {
  await runCauseEffect(store.initialize());
  const agent = await runCauseEffect(
    store.createAgent({ name: "Worker", description: "Works", avatarSeed: "usage-limit", avatarHue: null }),
  );
  const primary = {
    provider: providerForAgent(agent),
    accountId: agentProviderAccount(agent),
    model: agent.model,
  };
  const backup = { ...primary, model: "different-model" };
  gate.failed(agent.id, null, null, true, true, false, "Reason for the agent", false, true);
  assert.equal(gate.isFailed(backup), true);
  assert.equal(gate.isFailed({ ...backup, accountId: "other" }), false);
  assert.equal(gate.failureReason(primary, agent.id), "Reason for the agent");
  assert.equal(gate.failureReason(primary, "other"), null);
  assert.equal(gate.isUsageLimitFailure(primary), true);
  assert.equal(gate.isSpent(backup), false);
  assert.ok(gate.backupWaitEnd([backup]));
  accountWide = false;
  assert.equal(gate.isFailed(backup), false);
  assert.equal(gate.backupWaitEnd([backup]), null);
  gate.chosen(agent.id, primary);
  assert.equal(gate.passesOver(agent.id), false);
  gate.tryStarted(agent.id);
  assert.equal(gate.passesOver(agent.id), true);
  await runCauseEffect(gate.completed(agent.id, backup.model));
  assert.equal(gate.isFailed(primary), true);
  gate.failed(agent.id);
  assert.equal(gate.isSpent(primary), true);
  assert.equal(gate.isUsageLimitFailure(primary), false);
  assert.equal(gate.failureReason(primary, agent.id), null);
  accountWide = true;
  await runCauseEffect(gate.completed(agent.id, backup.model));
  assert.equal(gate.isFailed(primary), false);
  assert.deepEqual(released, [primary]);
  gate.notOffered(agent.id, backup.model);
  gate.failed(agent.id, null, null, false, false, false, null, true);
  assert.equal(gate.isUnlicensed(primary), true);
  assert.ok(gate.backupWaitEnd([backup]));
  const reset = Math.floor(Date.now() / 1000) + 90;
  await runCauseEffect(gate.reached(agent.id, reset));
  gate.retry(agent.id);
  await runCauseEffect(gate.credentialChanged(primary.provider, primary.accountId));
  assert.deepEqual(gate.failedModels(), []);
  assert.equal(gate.mayTry(agent.id), true);
  assert.equal(gate.mayDrain(agent.id), false);
  assert.equal(gate.backupWaitEnd([backup, primary]), reset);
  await runCauseEffect(gate.accountReset(primary.provider, primary.accountId));
  assert.equal(gate.mayTry(agent.id), false);
  assert.equal(gate.mayDrain(agent.id), true);
  assert.deepEqual(drained, [agent.id]);
  gate.notOffered(agent.id);
  await runCauseEffect(gate.dispose());
  assert.deepEqual(gate.failedModels(), []);
  assert.equal(gate.isFailed(primary), false);
} finally {
  await runCauseEffect(gate.dispose());
  database.close();
  await rm(root, { recursive: true, force: true });
}
const report = { ok: true, cases: 11, refusalBackoff: true, accountIsolation: true, reset: true, lifecycle: true };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
