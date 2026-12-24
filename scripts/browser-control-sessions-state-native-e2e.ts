import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "browser-control-sessions-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface Session {
  readonly id: string;
  readonly threadId: string;
  readonly turnId: string;
  readonly callId: string;
  readonly tabId: string | null;
  readonly action: string;
  readonly phase: string;
  readonly startedAt: string;
}

const created = call<{ readonly instance: number }>({ op: "browserControlSessions.create" });
const instance = created.instance;
const first: Session = {
  id: "s1",
  threadId: "thread-1",
  turnId: "turn-1",
  callId: "call-1",
  tabId: "7",
  action: "snapshot",
  phase: "acting",
  startedAt: "2026-01-01T00:00:00.000Z",
};
assert.equal(call<Session | null>({ op: "browserControlSessions.get", instance, id: "s1" }), null);
call<null>({ op: "browserControlSessions.set", instance, id: "s1", session: first });
assert.deepEqual(call<Session | null>({ op: "browserControlSessions.get", instance, id: "s1" }), first);
call<null>({
  op: "browserControlSessions.set",
  instance,
  id: "s2",
  session: { ...first, id: "s2", phase: "waiting" },
});
assert.deepEqual(call<Session[]>({ op: "browserControlSessions.values", instance }), [
  first,
  { ...first, id: "s2", phase: "waiting" },
]);
assert.equal(call<number>({ op: "browserControlSessions.size", instance }), 2);
call<null>({ op: "browserControlSessions.set", instance, id: "s1", session: { ...first, phase: "waiting" } });
assert.deepEqual(call<Session | null>({ op: "browserControlSessions.get", instance, id: "s1" }), {
  ...first,
  phase: "waiting",
});
assert.equal(call<boolean>({ op: "browserControlSessions.delete", instance, id: "s1" }), true);
assert.equal(call<boolean>({ op: "browserControlSessions.delete", instance, id: "s1" }), false);
call<null>({ op: "browserControlSessions.clear", instance });
assert.equal(call<number>({ op: "browserControlSessions.size", instance }), 0);
call<null>({ op: "browserControlSessions.drop", instance });
const report = { ok: true, cases: 7 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
