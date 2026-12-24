import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { QUEUE_DELIVERY_STATUSES } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const passed: string[] = [];
function check(label: string, actual: unknown, expected: unknown) {
  assert.deepStrictEqual(actual, expected, label);
  passed.push(label);
}

function plan(op: string, payload: DynamicRecord): unknown {
  return requireNative(
    nativeDocument("json", JSON.stringify(bridgeValue({ op: `agentPromptLogic.${op}`, ...payload }))),
  );
}

const editPlan = (action: string, finished: string | null) => plan("x99", { a: action, f: finished });
const laneOrder = (queue: string[], lane: string[], requested: string[], editing: string[]) =>
  plan("x100", { q: queue, l: lane, r: requested, e: editing });

for (const action of ["begin", "retain-attachments", "save", "cancel"]) {
  check(`A pending edit permits ${action}`, editPlan(action, null), { o: "apply", d: false });
}
for (const finished of ["cancel", "save"]) {
  for (const action of ["begin", "retain-attachments"]) {
    check(`${action} is rejected after ${finished}`, editPlan(action, finished), { o: "finished", d: false });
  }
}
check("A repeated save discards drafts and checks the saved payload", editPlan("save", "save"), {
  o: "verifySave",
  d: true,
});
check("A save after cancellation discards drafts before the error", editPlan("save", "cancel"), {
  o: "cancelled",
  d: true,
});
check("Cancel cannot undo a save", editPlan("cancel", "save"), { o: "saved", d: false });
check("Repeat cancellation reads the current queue", editPlan("cancel", "cancel"), { o: "replay", d: false });

const queue = ["routine", "a", "task", "held", "b", "tail"];
const lane = ["a", "held", "b"];
check("Only positions in the specified lane change", laneOrder(queue, lane, ["b", "a"], ["held"]), [
  "routine",
  "b",
  "task",
  "held",
  "a",
  "tail",
]);
check("An omitted row must still be held for editing", laneOrder(queue, lane, ["b", "a"], []), null);
check("A different task cannot supply a row", laneOrder(queue, lane, ["b", "a", "task"], ["held"]), null);
check("An empty order leaves all held rows in place", laneOrder(queue, lane, [], lane), queue);
check(
  "Unicode IDs use exact matching",
  laneOrder(["猫", "🐈", "\u00e9", "e\u0301"], ["猫", "e\u0301"], ["e\u0301", "猫"], []),
  ["e\u0301", "🐈", "\u00e9", "猫"],
);
const otherLanes = Array.from({ length: 2_000 }, (_, index) => `other-lane-${index.toString().padStart(20, "0")}`);
check(
  "A large queue only needs two replacement positions",
  laneOrder(["a", ...otherLanes, "b"], ["a", "b"], ["b", "a"], []),
  ["b", ...otherLanes, "a"],
);

const active = { a: "turn-🐈-\u00e9", e: "turn-🐈-\u00e9", t: false, r: false, s: null };
const task = { ...active, t: true };
const routine = { ...task, r: true };
const routes: readonly (readonly [string, DynamicRecord, string])[] = [
  ["agent-thread", active, "agent"],
  ["task-thread", task, "task"],
  ["routine-before-turn-binding", routine, "routine"],
  ["active-routine", { ...routine, s: true }, "routine"],
  ["task-after-routine", { ...routine, s: false }, "task"],
  ["agent-after-routine", { ...active, r: true, s: false }, "agent"],
  ["idle", { ...routine, a: null }, "turnChanged"],
  ["empty-turn", { ...active, a: "", e: "" }, "turnChanged"],
  ["replaced-turn", { ...routine, e: "turn-🐈-e\u0301" }, "turnChanged"],
];
for (const [label, fields, expected] of routes) check(`Steer route ${label}`, plan("x101", fields), expected);

const owner = "agent-\u00e9";
const delivery = (agentId: string, channel: boolean, recipient: string | null, status: string | null) =>
  plan("x102", { a: agentId, c: channel, r: recipient, s: status });
check("Steer delivery channel-task", delivery(owner, true, null, null), "channel");
check("Steer delivery missing", delivery(owner, false, null, null), "unavailable");
check("Steer delivery different agent", delivery("agent-e\u0301", false, owner, "queued"), "unavailable");
for (const status of QUEUE_DELIVERY_STATUSES) {
  const expected = status === "queued" ? "queued" : "unavailable";
  check(`Steer delivery ${status}`, delivery(owner, false, owner, status), expected);
}

const user = { p: "codex", k: "user", s: false, b: false, r: false, u: true };
const ordinary = { f: null, w: "never", n: "user", r: false };
const claude = { ...user, p: "claude" };
const claudeResult = { ...ordinary, n: "none", r: true };
const steers: readonly (readonly [string, DynamicRecord, DynamicRecord])[] = [
  ["A user steer includes the user note", user, ordinary],
  ["A slash command has no note", { ...user, s: true }, { ...ordinary, n: "none" }],
  ["An agent uses the teammate note", { ...user, k: "agent", s: true }, { ...ordinary, n: "teammate" }],
  ["Claude frames a normal steer as a user message", claude, claudeResult],
  ["A busy Claude user steer checks the open question", { ...claude, b: true }, { ...claudeResult, w: "ifAskingUser" }],
  ["A busy Claude agent steer waits for tools", { ...claude, k: "agent", b: true }, { ...claudeResult, w: "always" }],
  [
    "A busy Claude routine steer waits for tools",
    { ...claude, k: "routine", b: true },
    { ...claudeResult, w: "always" },
  ],
  ["Grok frames its own note without waiting", { ...user, p: "grok", b: true }, { ...ordinary, n: "none" }],
];
for (const [label, fields, expected] of steers) check(label, plan("x103", fields), expected);
check("The routine restriction has priority over unsupported models", plan("x103", { ...user, r: true, u: false }), {
  f: "steer-failed",
  w: null,
  n: null,
  r: false,
});
check("Unsupported models keep the message queued", plan("x103", { ...user, u: false }), {
  f: "provider-unsupported",
  w: null,
  n: null,
  r: false,
});

const directory = resolve(import.meta.dirname, "..", ".openbot-build", "queue-control-planning-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(resolve(directory, "report.json"), `${JSON.stringify({ count: passed.length, passed }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ count: passed.length })}\n`);
