import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "provider-runtime-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "providerRuntime.create" });
const instance = created.instance;
for (const name of [
  "replacingCli",
  "restartsKeepingTurns",
  "updatesWhenIdle",
  "environmentReloadPending",
  "usageUnreported",
  "usageReadFailed",
  "relisting",
  "lateRelists",
  "reportedMcpFailures",
  "released",
  "firstSignInFailureRechecked",
  "startWaitsForUser",
  "exitRecovery",
] as const) {
  assert.equal(call<boolean>({ op: "providerRuntime.setHas", instance, name, value: "codex" }), false);
  call<null>({ op: "providerRuntime.setAdd", instance, name, value: "codex" });
  call<null>({ op: "providerRuntime.setAdd", instance, name, value: "claude" });
  assert.equal(call<boolean>({ op: "providerRuntime.setHas", instance, name, value: "codex" }), true);
  assert.equal(call<number>({ op: "providerRuntime.setSize", instance, name }), 2);
  call<null>({ op: "providerRuntime.setAdd", instance, name, value: "codex" });
  assert.equal(call<number>({ op: "providerRuntime.setSize", instance, name }), 2);
  assert.equal(call<boolean>({ op: "providerRuntime.setDelete", instance, name, value: "codex" }), true);
  assert.equal(call<boolean>({ op: "providerRuntime.setDelete", instance, name, value: "codex" }), false);
  call<null>({ op: "providerRuntime.setClear", instance, name });
  assert.equal(call<number>({ op: "providerRuntime.setSize", instance, name }), 0);
}
call<null>({ op: "providerRuntime.setAdd", instance, name: "environmentReloadPending", value: "codex" });
call<null>({ op: "providerRuntime.setAdd", instance, name: "environmentReloadPending", value: "claude" });
assert.deepEqual(call<string[]>({ op: "providerRuntime.setKeys", instance, name: "environmentReloadPending" }), [
  "codex",
  "claude",
]);
for (const name of [
  "restartWaitsSince",
  "environmentReloadWaitsSince",
  "lastUsed",
  "restartAttempts",
  "startFailures",
  "slowStarts",
  "activatedAt",
  "usageForgets",
  "activations",
  "ownResetCredits",
] as const) {
  assert.equal(call<number | null>({ op: "providerRuntime.mapGet", instance, name, key: "codex" }), null);
  call<null>({ op: "providerRuntime.mapSet", instance, name, key: "codex", value: 1000 });
  assert.equal(call<number | null>({ op: "providerRuntime.mapGet", instance, name, key: "codex" }), 1000);
  call<null>({ op: "providerRuntime.mapSet", instance, name, key: "codex", value: 2000 });
  assert.equal(call<number | null>({ op: "providerRuntime.mapGet", instance, name, key: "codex" }), 2000);
  call<null>({ op: "providerRuntime.mapDelete", instance, name, key: "codex" });
  assert.equal(call<number | null>({ op: "providerRuntime.mapGet", instance, name, key: "codex" }), null);
}
assert.equal(call<number | null>({ op: "providerRuntime.mapGet", instance, name: "slowStarts", key: "codex" }), null);
call<null>({ op: "providerRuntime.mapSet", instance, name: "slowStarts", key: "codex", value: 5000 });
assert.equal(call<boolean>({ op: "providerRuntime.mapHas", instance, name: "slowStarts", key: "codex" }), true);
call<null>({ op: "providerRuntime.mapClear", instance, name: "slowStarts" });
assert.equal(call<boolean>({ op: "providerRuntime.mapHas", instance, name: "slowStarts", key: "codex" }), false);
call<null>({ op: "providerRuntime.mapSet", instance, name: "poolInUse", key: "codex", value: "account-1" });
assert.equal(
  call<string | null>({ op: "providerRuntime.mapGet", instance, name: "poolInUse", key: "codex" }),
  "account-1",
);
call<null>({ op: "providerRuntime.mapSet", instance, name: "poolInUse", key: "codex", value: null });
assert.equal(call<string | null>({ op: "providerRuntime.mapGet", instance, name: "poolInUse", key: "codex" }), null);
call<null>({ op: "providerRuntime.mapSet", instance, name: "ownResetCredits", key: "codex", value: null });
assert.equal(
  call<number | null>({ op: "providerRuntime.mapGet", instance, name: "ownResetCredits", key: "codex" }),
  null,
);
call<null>({
  op: "providerRuntime.mapSet",
  instance,
  name: "lastErrors",
  key: "codex",
  value: { message: "boom", at: 10, serial: 1 },
});
assert.deepEqual(
  call<{ message: string; at: number; serial: number } | null>({
    op: "providerRuntime.mapGet",
    instance,
    name: "lastErrors",
    key: "codex",
  }),
  {
    message: "boom",
    at: 10,
    serial: 1,
  },
);
call<null>({ op: "providerRuntime.mapDelete", instance, name: "lastErrors", key: "codex" });
assert.equal(
  call<{ message: string; at: number; serial: number } | null>({
    op: "providerRuntime.mapGet",
    instance,
    name: "lastErrors",
    key: "codex",
  }),
  null,
);
interface CliInfo {
  readonly executable: string;
  readonly version: string;
  readonly source: string;
}
call<null>({
  op: "providerRuntime.mapSet",
  instance,
  name: "cli",
  key: "codex",
  value: { executable: "/bin/codex", version: "1.2", source: "system" },
});
assert.deepEqual(call<CliInfo | null>({ op: "providerRuntime.mapGet", instance, name: "cli", key: "codex" }), {
  executable: "/bin/codex",
  version: "1.2",
  source: "system",
});
assert.deepEqual(call<Array<[string, CliInfo]>>({ op: "providerRuntime.mapEntries", instance, name: "cli" }), [
  ["codex", { executable: "/bin/codex", version: "1.2", source: "system" }],
]);
call<null>({
  op: "providerRuntime.mapSet",
  instance,
  name: "passedOverClis",
  key: "claude",
  value: { source: "system", version: "2.0" },
});
assert.deepEqual(
  call<Array<[string, { source: string; version: string }]>>({
    op: "providerRuntime.mapEntries",
    instance,
    name: "passedOverClis",
  }),
  [["claude", { source: "system", version: "2.0" }]],
);
call<null>({ op: "providerRuntime.mapDelete", instance, name: "cli", key: "codex" });
assert.equal(call<CliInfo | null>({ op: "providerRuntime.mapGet", instance, name: "cli", key: "codex" }), null);
call<null>({
  op: "providerRuntime.mapSet",
  instance,
  name: "signInFiles",
  key: "codex",
  value: { paths: ["a"], seen: "v1" },
});
assert.equal(call<number>({ op: "providerRuntime.mapSize", instance, name: "signInFiles" }), 1);
assert.equal(call<boolean>({ op: "providerRuntime.mapHas", instance, name: "signInFiles", key: "codex" }), true);
call<null>({ op: "providerRuntime.mapSet", instance, name: "compactionModes", key: "codex", value: "handoff" });
assert.equal(
  call<string | null>({ op: "providerRuntime.mapGet", instance, name: "compactionModes", key: "codex" }),
  "handoff",
);
call<null>({
  op: "providerRuntime.mapSet",
  instance,
  name: "customAgentUsage",
  key: "agent-1",
  value: { prompt: "p", text: null, readAt: 5 },
});
assert.deepEqual(
  call<Array<[string, { prompt: string; text: string | null; readAt: number }]>>({
    op: "providerRuntime.mapEntries",
    instance,
    name: "customAgentUsage",
  }),
  [["agent-1", { prompt: "p", text: null, readAt: 5 }]],
);
call<null>({ op: "providerRuntime.drop", instance });
const report = { ok: true, cases: 12 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
