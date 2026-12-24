import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "agent-service-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "agentService.create" });
const instance = created.instance;
call<null>({ op: "agentService.requestedNewChatAdd", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "agentService.requestedNewChatHas", instance, agentId: "agent-1" }), true);
assert.equal(call<boolean>({ op: "agentService.requestedNewChatDelete", instance, agentId: "agent-1" }), true);
assert.equal(call<boolean>({ op: "agentService.requestedNewChatHas", instance, agentId: "agent-1" }), false);
call<null>({ op: "agentService.settlingTaskAdd", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "agentService.settlingTaskHas", instance, agentId: "agent-1" }), true);
call<null>({ op: "agentService.settlingTaskDelete", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "agentService.settlingTaskHas", instance, agentId: "agent-1" }), false);
call<null>({ op: "agentService.welcomeSkipAdd", instance, agentId: "agent-1" });
assert.equal(call<boolean>({ op: "agentService.welcomeSkipDelete", instance, agentId: "agent-1" }), true);
assert.equal(call<boolean>({ op: "agentService.welcomeSkipDelete", instance, agentId: "agent-1" }), false);
call<null>({ op: "agentService.stoppedTurnSet", instance, agentId: "agent-1", turnId: "turn-1" });
assert.equal(call<string | null>({ op: "agentService.stoppedTurnGet", instance, agentId: "agent-1" }), "turn-1");
call<null>({ op: "agentService.failedStopSet", instance, key: "agent-1:task-1", value: "stop" });
assert.equal(call<string | null>({ op: "agentService.failedStopGet", instance, key: "agent-1:task-1" }), "stop");
call<null>({ op: "agentService.failedStopDelete", instance, key: "agent-1:task-1" });
assert.equal(call<string | null>({ op: "agentService.failedStopGet", instance, key: "agent-1:task-1" }), null);
call<null>({ op: "agentService.requestedNewChatAdd", instance, agentId: "agent-2" });
call<null>({ op: "agentService.clear", instance });
assert.equal(call<boolean>({ op: "agentService.requestedNewChatHas", instance, agentId: "agent-2" }), false);
call<null>({ op: "agentService.threadsWithoutGithubSet", instance, threadId: "thread-1", mark: 4 });
assert.equal(call<number | null>({ op: "agentService.threadsWithoutGithubGet", instance, threadId: "thread-1" }), 4);
call<null>({ op: "agentService.threadsWithoutGithubDelete", instance, threadId: "thread-1" });
assert.equal(call<number | null>({ op: "agentService.threadsWithoutGithubGet", instance, threadId: "thread-1" }), null);
call<null>({ op: "agentService.unsavedTurnEndSet", instance, turnId: "turn-1", queued: "a\nb" });
assert.equal(call<boolean>({ op: "agentService.unsavedTurnEndHas", instance, turnId: "turn-1" }), true);
assert.equal(call<string | null>({ op: "agentService.unsavedTurnEndGet", instance, turnId: "turn-1" }), "a\nb");
call<null>({ op: "agentService.unsavedTurnEndDelete", instance, turnId: "turn-1" });
assert.equal(call<boolean>({ op: "agentService.unsavedTurnEndHas", instance, turnId: "turn-1" }), false);
const steer = { agentId: "agent-1", taskId: null, threadId: "thread-1" };
call<null>({ op: "agentService.steerSet", instance, deliveryId: "delivery-1", value: steer });
assert.deepEqual(call<Array<[string, typeof steer]>>({ op: "agentService.steerEntries", instance }), [
  ["delivery-1", steer],
]);
call<null>({ op: "agentService.steerDelete", instance, deliveryId: "delivery-1" });
assert.deepEqual(call<Array<[string, typeof steer]>>({ op: "agentService.steerEntries", instance }), []);
call<null>({ op: "agentService.poolReadSet", instance, provider: "codex", mark: 10 });
assert.equal(call<number | null>({ op: "agentService.poolReadGet", instance, provider: "codex" }), 10);
call<null>({ op: "agentService.poolReadingAdd", instance, provider: "codex" });
assert.equal(call<boolean>({ op: "agentService.poolReadingHas", instance, provider: "codex" }), true);
call<null>({ op: "agentService.poolReadingDelete", instance, provider: "codex" });
assert.equal(call<boolean>({ op: "agentService.poolReadingHas", instance, provider: "codex" }), false);
call<null>({ op: "agentService.poolReadDelete", instance, provider: "codex" });
assert.equal(call<number | null>({ op: "agentService.poolReadGet", instance, provider: "codex" }), null);
call<null>({ op: "agentService.fromChromeAdd", instance, deliveryId: "delivery-2" });
assert.equal(call<boolean>({ op: "agentService.fromChromeHas", instance, deliveryId: "delivery-2" }), true);
assert.deepEqual(call<string[]>({ op: "agentService.fromChromeKeys", instance }), ["delivery-2"]);
assert.equal(call<number>({ op: "agentService.fromChromeSize", instance }), 1);
call<null>({ op: "agentService.fromChromeDelete", instance, deliveryId: "delivery-2" });
const relayed = { request: { text: "hello" }, heard: "hello" };
call<null>({ op: "agentService.liveVoiceSet", instance, deliveryId: "delivery-3", value: relayed });
assert.deepEqual(
  call<typeof relayed | null>({ op: "agentService.liveVoiceGet", instance, deliveryId: "delivery-3" }),
  relayed,
);
assert.deepEqual(call<string[]>({ op: "agentService.liveVoiceKeys", instance }), ["delivery-3"]);
assert.equal(call<number>({ op: "agentService.liveVoiceSize", instance }), 1);
call<null>({ op: "agentService.liveVoiceDelete", instance, deliveryId: "delivery-3" });
assert.equal(call<boolean>({ op: "agentService.signInProviderHas", instance, provider: "codex" }), false);
call<null>({ op: "agentService.signInProvidersReplace", instance, providers: ["codex", "claude"] });
assert.equal(call<boolean>({ op: "agentService.signInProviderHas", instance, provider: "codex" }), true);
assert.deepEqual(call<string[]>({ op: "agentService.signInProviderKeys", instance }), ["codex", "claude"]);
call<null>({ op: "agentService.signInProvidersReplace", instance, providers: ["codex"] });
assert.equal(call<boolean>({ op: "agentService.signInProviderHas", instance, provider: "claude" }), false);
assert.deepEqual(call<string[]>({ op: "agentService.signInProviderKeys", instance }), ["codex"]);
call<null>({ op: "agentService.clear", instance });
assert.deepEqual(call<string[]>({ op: "agentService.signInProviderKeys", instance }), []);
call<null>({ op: "agentService.drop", instance });
const report = { ok: true, cases: 21 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
