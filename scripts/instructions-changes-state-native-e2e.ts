import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "instructions-changes-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface BaselineSnapshot {
  readonly text: string | null;
  readonly turns: readonly string[];
  readonly saves: number;
  readonly beforeWrites: readonly string[];
  readonly agentTexts: readonly string[];
}

const created = call<{ readonly instance: number }>({ op: "instructionsChanges.create" });
const instance = created.instance;
assert.equal(call<boolean>({ op: "instructionsChanges.hasBaseline", instance, agentId: "agent-1" }), false);
assert.equal(
  call<boolean>({ op: "instructionsChanges.startTurnBegin", instance, agentId: "agent-1", turnId: "turn-1" }),
  true,
);
assert.equal(
  call<boolean>({ op: "instructionsChanges.startTurnBegin", instance, agentId: "agent-1", turnId: "turn-2" }),
  false,
);
assert.deepEqual(call<BaselineSnapshot | null>({ op: "instructionsChanges.snapshot", instance, agentId: "agent-1" }), {
  text: null,
  turns: ["turn-1", "turn-2"],
  saves: 0,
  beforeWrites: [],
  agentTexts: [],
});
call<null>({ op: "instructionsChanges.setBaselineTextIfNull", instance, agentId: "agent-1", text: "base" });
call<null>({ op: "instructionsChanges.setBaselineTextIfNull", instance, agentId: "agent-1", text: "other" });
assert.equal(
  call<BaselineSnapshot | null>({ op: "instructionsChanges.snapshot", instance, agentId: "agent-1" })?.text,
  "base",
);
call<null>({ op: "instructionsChanges.pushBeforeWrite", instance, agentId: "agent-1", text: "outside-edit" });
call<null>({ op: "instructionsChanges.addAgentText", instance, agentId: "agent-1", text: "agent-wrote" });
assert.equal(
  call<number | null>({ op: "instructionsChanges.finishTurnPrepare", instance, agentId: "agent-1", turnId: "turn-1" }),
  0,
);
assert.deepEqual(
  call<{ before: string; after: string } | null>({
    op: "instructionsChanges.finishTurnCommit",
    instance,
    agentId: "agent-1",
    turnId: "turn-1",
    saves: 0,
    after: "after-1",
  }),
  { before: "outside-edit", after: "after-1" },
);
assert.deepEqual(call<BaselineSnapshot | null>({ op: "instructionsChanges.snapshot", instance, agentId: "agent-1" }), {
  text: "after-1",
  turns: ["turn-2"],
  saves: 0,
  beforeWrites: [],
  agentTexts: [],
});
call<null>({ op: "instructionsChanges.dropTurn", instance, agentId: "agent-1", turnId: "turn-2" });
assert.equal(call<BaselineSnapshot | null>({ op: "instructionsChanges.snapshot", instance, agentId: "agent-1" }), null);
assert.equal(
  call<boolean>({ op: "instructionsChanges.startTurnBegin", instance, agentId: "agent-2", turnId: "turn-3" }),
  true,
);
call<null>({ op: "instructionsChanges.savingSet", instance, agentId: "agent-2", text: "saved-text" });
assert.equal(call<string | null>({ op: "instructionsChanges.savingGet", instance, agentId: "agent-2" }), "saved-text");
call<null>({
  op: "instructionsChanges.savingComplete",
  instance,
  agentId: "agent-2",
  text: "newtext",
  written: true,
});
assert.equal(call<string | null>({ op: "instructionsChanges.savingGet", instance, agentId: "agent-2" }), null);
assert.deepEqual(call<BaselineSnapshot | null>({ op: "instructionsChanges.snapshot", instance, agentId: "agent-2" }), {
  text: "newtext",
  turns: ["turn-3"],
  saves: 1,
  beforeWrites: [],
  agentTexts: [],
});
call<null>({
  op: "instructionsChanges.savingComplete",
  instance,
  agentId: "agent-2",
  text: "ignored",
  written: false,
});
assert.equal(
  call<BaselineSnapshot | null>({ op: "instructionsChanges.snapshot", instance, agentId: "agent-2" })?.saves,
  1,
);
assert.equal(
  call<boolean>({ op: "instructionsChanges.startTurnBegin", instance, agentId: "agent-3", turnId: "turn-4" }),
  true,
);
assert.equal(
  call<boolean>({ op: "instructionsChanges.startTurnBegin", instance, agentId: "agent-3", turnId: "turn-5" }),
  false,
);
call<null>({ op: "instructionsChanges.setBaselineTextIfNull", instance, agentId: "agent-3", text: "base3" });
call<null>({ op: "instructionsChanges.savingSet", instance, agentId: "agent-3", text: "match" });
assert.equal(
  call<{ before: string; after: string } | null>({
    op: "instructionsChanges.finishTurnCommit",
    instance,
    agentId: "agent-3",
    turnId: "turn-4",
    saves: 0,
    after: "match",
  }),
  null,
);
assert.equal(
  call<BaselineSnapshot | null>({ op: "instructionsChanges.snapshot", instance, agentId: "agent-3" })?.text,
  "match",
);
call<null>({ op: "instructionsChanges.drop", instance });
const report = { ok: true, cases: 12 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
