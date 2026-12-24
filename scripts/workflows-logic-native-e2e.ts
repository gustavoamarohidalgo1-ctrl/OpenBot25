import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "workflows-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

let cases = 0;

for (const key of ["w", "t", "c"]) {
  const texts = call<string[]>({ op: "workflowsLogic.texts", k: key });
  assert.ok(texts.length > 0);
  assert.equal(typeof texts[0], "string");
  cases++;
}

assert.deepEqual(call({ op: "workflowsLogic.errorTextPlan", k: "error.backend.attachLimit", l: 7, f: null }), {
  s: true,
  p: { limit: "7" },
});
assert.deepEqual(call({ op: "workflowsLogic.errorTextPlan", k: "error.workflow.answerSetup", l: null, f: "a, b" }), {
  s: true,
  p: { fields: "a, b" },
});
assert.deepEqual(call({ op: "workflowsLogic.errorTextPlan", k: "custom.unknown", l: null, f: null }), { s: false });
assert.equal(call<string>({ op: "workflowsLogic.outputErrorKey", r: "gone" }), "error.workflow.outputConnectionOff");
cases += 4;

const namespaces = [
  {
    name: "openbot",
    description: "OpenBot",
    tools: [{ name: "alpha", description: "Alpha tool", inputSchema: { type: "object", properties: {} } }],
  },
  {
    name: "openbot_browser",
    description: "Browser",
    tools: [{ name: "run_script", description: "Run script", inputSchema: { type: "object", properties: {} } }],
  },
];
const catalog = call<Array<{ name: string; namespace: string; tool: string; inputSchema: DynamicRecord }>>({
  op: "workflowsLogic.catalogFromNamespaces",
  n: namespaces,
});
assert.equal(catalog.length, 2);
assert.equal(catalog[0]?.name, "openbot.alpha");
cases++;

const plan = call<{ ok: boolean; ready: number[]; found: unknown[] }>({
  op: "workflowsLogic.searchPlan",
  c: catalog,
  a: { query: "alpha" },
  o: "openbot",
  b: "openbot_browser",
  s: "openbot_browser.run_script",
});
assert.equal(plan.ok, true);
assert.deepEqual(plan.ready, [0]);
cases++;

const guidance = catalog.map(() => ["Guidance line"]);
const search = call<{
  ok: boolean;
  r: { call?: string; tools: Array<{ name: string }>; guidance?: string[]; note?: string };
}>({
  op: "workflowsLogic.discoverTools",
  c: catalog,
  a: { query: "alpha" },
  o: "openbot",
  b: "openbot_browser",
  s: "openbot_browser.run_script",
  g: guidance,
  t: "tool_search",
  n: "call note",
  d: "browser note",
});
assert.equal(search.ok, true);
assert.equal(search.r.call, "call note");
assert.equal(search.r.tools[0]?.name, "openbot.alpha");
assert.deepEqual(search.r.guidance, ["Guidance line"]);
assert.equal(search.r.note, "browser note");
cases++;

const describe = call<{
  ok: boolean;
  r: { call?: string; tools: Array<{ name: string }>; guidance?: string[] };
  m: string[];
}>({
  op: "workflowsLogic.discoverTools",
  c: catalog,
  a: { names: ["openbot.alpha"] },
  o: "openbot",
  b: "openbot_browser",
  s: "openbot_browser.run_script",
  g: guidance,
  t: "tool_describe",
  n: "call note",
  d: "browser note",
});
assert.equal(describe.ok, true);
assert.equal(describe.r.call, "call note");
assert.equal(describe.r.tools[0]?.name, "openbot.alpha");
assert.deepEqual(describe.m, []);
cases++;

assert.equal(
  call<boolean>({
    op: "workflowsLogic.givesBrowserSchemas",
    t: [{ name: "openbot_browser.run_script", inputSchema: {} }],
    p: "openbot_browser",
  }),
  true,
);
assert.equal(
  call<boolean>({ op: "workflowsLogic.givesBrowserSchemas", t: [{ name: "other.x" }], p: "openbot_browser" }),
  false,
);
cases += 2;

assert.deepEqual(
  call({ op: "workflowsLogic.deferredCallContext", a: { name: "mcp__openbot__tool_search" }, c: catalog }),
  { d: true, n: false },
);
assert.deepEqual(
  call({ op: "workflowsLogic.deferredCallPlan", r: { name: "openbot.alpha", arguments: {} }, i: {}, s: {} }),
  { name: "openbot.alpha", arguments: {} },
);
cases += 2;

const mcp = call<Array<[string, { name: string; inputSchema: DynamicRecord }]>>({
  op: "workflowsLogic.mcpCatalogTools",
  c: catalog,
  g: catalog.map(() => ["line"]),
  s: [],
});
assert.equal(mcp.length, 2);
assert.equal(mcp[0]?.[0], "openbot.alpha");
assert.equal(mcp[0]?.[1].name, "alpha");
assert.equal(mcp[0]?.[1].inputSchema.description, "line");
cases++;

const state = call<{ instance: number }>({ op: "customEndpointsState.create" });
const available = call<{ unchanged: boolean; m?: Array<{ id: string }> }>({
  op: "workflowsLogic.availablePlan",
  o: [{ id: "ep1/model", provider: "opencode" }],
  e: [["ep1", { harness: "opencode", modelIds: ["model"] }]],
  p: null,
  a: [],
  i: state.instance,
});
assert.equal(available.unchanged, false);
assert.deepEqual(
  available.m?.map((option) => option.id),
  ["ep1/model"],
);
cases++;

assert.deepEqual(
  call({ op: "workflowsLogic.beginChange", i: state.instance, e: "ep1", h: "opencode", c: "opencode" }),
  { revision: 1, previous: { opencode: null, pi: null } },
);
assert.equal(call({ op: "workflowsLogic.commitChange", i: state.instance, r: 1 }), null);
assert.equal(call<boolean>({ op: "workflowsLogic.clearReleased", i: state.instance, h: "opencode", r: 0 }), false);
cases += 3;

const agent = { id: "a1", provider: "opencode", model: "ep1/model", providerAccountId: undefined };
assert.equal(
  call({
    op: "workflowsLogic.recordPendingMoves",
    i: state.instance,
    e: "ep1",
    f: "opencode",
    t: "pi",
    a: [agent],
  }),
  null,
);
assert.deepEqual(call<string[]>({ op: "workflowsLogic.pendingEndpointIds", i: state.instance, a: [agent] }), ["ep1"]);
assert.equal(
  call<boolean>({
    op: "workflowsLogic.waitingHarness",
    i: state.instance,
    h: "pi",
    a: [agent],
    x: { ep1: "pi" },
  }),
  true,
);
const movePlan = call<Array<[typeof agent, { id: string }]>>({
  op: "workflowsLogic.harnessMovePlan",
  i: state.instance,
  h: "pi",
  a: [agent],
  m: [{ id: "ep1/model", provider: "pi", defaultReasoningEffort: "high" }],
  s: [["ep1", { harness: "opencode", modelIds: ["model"] }]],
  x: { ep1: "pi" },
});
assert.equal(movePlan.length, 1);
assert.equal(movePlan[0]?.[1].id, "ep1/model");
cases += 4;

const abandoned = call<Array<[string, string[]]>>({
  op: "workflowsLogic.abandonMovesPlan",
  i: state.instance,
  h: "pi",
  a: [agent],
  x: { ep1: "pi" },
});
assert.deepEqual(abandoned, [["opencode", ["a1"]]]);
assert.equal(
  call<boolean>({ op: "workflowsLogic.waitingHarness", i: state.instance, h: "pi", a: [agent], x: { ep1: "pi" } }),
  false,
);
cases += 2;
call({ op: "customEndpointsState.drop", instance: state.instance });

const flowState = call<number>({ op: "workflowsFlow.createState" });
assert.deepEqual(
  call({
    op: "workflowsLogic.agentRunContext",
    s: { id: "step-1", runId: "run-1", workflowId: "wf-1", createdAt: "2026-01-01T00:00:00.000Z" },
    r: { scheduledFor: "2026-01-02T00:00:00.000Z", startedAt: "2026-01-01T00:00:00.000Z" },
    t: "Workflow",
  }),
  { id: "run-1", routineId: "wf-1", routineName: "Workflow", scheduledFor: "2026-01-02T00:00:00.000Z" },
);
assert.deepEqual(call({ op: "workflowsLogic.triggerOutputPlan", n: { fields: {} }, r: { payload: "hello" } }), {
  k: "p",
  t: "hello",
});
assert.equal(
  call<string>({ op: "workflowsLogic.executeOutputPlan", n: { kind: "output", fields: { target: "github" } } }),
  "sendGitHub",
);
const step = { id: "step-1", nodeId: "node-1", kind: "agent", status: "running", deliveryId: "d1" };
const latest = call<Array<[string, { id: string }]>>({
  op: "workflowsLogic.latestSteps",
  s: [step],
  f: null,
});
assert.equal(latest[0]?.[0], "node-1");
assert.equal(latest[0]?.[1].id, "step-1");
assert.equal(call<boolean>({ op: "workflowsLogic.queueShown", i: flowState, s: step, d: "queued" }), true);
assert.deepEqual(call<string[]>({ op: "workflowsLogic.queueIds", i: flowState }), ["step-1"]);
assert.equal(call<boolean>({ op: "workflowsLogic.queueSettle", i: flowState, s: "step-1" }), true);
assert.deepEqual(call<string[]>({ op: "workflowsLogic.queueIds", i: flowState }), []);
cases += 7;
call({ op: "workflowsFlow.dropState", instance: flowState });

const report = { ok: true, cases };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
