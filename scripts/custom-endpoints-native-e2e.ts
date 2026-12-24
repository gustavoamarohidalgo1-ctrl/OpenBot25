import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = resolve(import.meta.dirname, "../.openbot-build/custom-endpoints-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue({ op, ...payload }))));
}

const passed: string[] = [];
function check(name: string, actual: unknown, expected: unknown): void {
  assert.deepStrictEqual(actual, expected, name);
  passed.push(name);
}

interface Model extends DynamicRecord {
  readonly id: string;
  readonly provider: string;
}
interface Agent extends DynamicRecord {
  readonly id: string;
  readonly provider: string;
  readonly model: string;
}
interface OffListEntry {
  readonly a: Agent;
  readonly p: { readonly v: boolean; readonly b: boolean; readonly t: DynamicRecord | null; readonly r: DynamicRecord };
}

const { instance } = call<{ readonly instance: number }>("customEndpointsState.create");
const plan = <T>(op: string, payload: DynamicRecord): T => call<T>(`workflowsLogic.${op}`, { i: instance, ...payload });
const state = <T>(op: string, payload: DynamicRecord = {}): T =>
  call<T>(`customEndpointsState.${op}`, { instance, ...payload });
const model = (id: string, provider = "opencode", extra: DynamicRecord = {}): Model => ({
  id,
  provider,
  name: id,
  defaultReasoningEffort: "medium",
  supportedReasoningEfforts: ["low", "medium", "high"],
  ...extra,
});
const agent = (id: string, provider: string, modelId: string, extra: DynamicRecord = {}): Agent => ({
  id,
  provider,
  model: modelId,
  reasoningEffort: "medium",
  ...extra,
});

const listed = ["ep/model-a", "ep/model-a/high", "ep/model-a/weird", "ep/model-b", "other/model-a", "gpt-5"].map((id) =>
  model(id),
);
const available = (preference: DynamicRecord | null, agents: Agent[]): string[] =>
  plan<{ readonly m: Model[] }>("availablePlan", {
    o: listed,
    e: [["ep", { harness: "opencode", modelIds: ["model-a"] }]],
    p: preference,
    a: agents.map((entry) => [entry.provider, entry]),
  }).m.map((entry) => entry.id);
const saved = ["ep/model-a", "ep/model-a/high", "other/model-a", "gpt-5"];
check("available-hides-unsaved-models", available(null, []), saved);
check(
  "available-keeps-the-preferred-model",
  available({ provider: "opencode", model: "ep/model-b" }, []),
  ["ep/model-a", "ep/model-a/high", "ep/model-b", "other/model-a", "gpt-5"],
);
check(
  "available-keeps-a-model-in-use",
  available(null, [agent("a1", "opencode", "ep/model-a/weird")]),
  ["ep/model-a", "ep/model-a/high", "ep/model-a/weird", "other/model-a", "gpt-5"],
);
check("available-ignores-another-provider", available(null, [agent("a1", "pi", "ep/model-b")]), saved);
check("available-without-endpoints", plan("availablePlan", { o: listed, e: [], p: null, a: [] }), { unchanged: true });

const serves = (provider: string, modelId = "ep/model-a") => state<boolean>("serves", { modelId, provider });
const servesClient = (clientRevision: number | null, endpointHarness: string | null) =>
  state<boolean>("servesClient", { modelId: "ep/model-a", provider: "opencode", endpointHarness, clientRevision });
check("serves-before-a-change", serves("opencode"), true);
const first = plan<{ readonly revision: number; readonly previous: DynamicRecord }>("beginChange", {
  e: "ep",
  h: "opencode",
  c: "pi",
});
check("first-change", first, { revision: 1, previous: { opencode: null, pi: null } });
check("change-blocks-both-harnesses", [serves("opencode"), serves("pi"), serves("codex")], [false, false, true]);
check("change-permits-other-endpoints", serves("opencode", "other/model-a"), true);
check("available-hides-a-changing-endpoint", available(null, []), ["other/model-a", "gpt-5"]);
check(
  "client-revision",
  [servesClient(0, "opencode"), servesClient(1, "opencode"), servesClient(1, "pi"), servesClient(1, null)],
  [false, true, false, false],
);
check("client-without-revision-before-commit", servesClient(null, "opencode"), false);
plan("commitChange", { r: first.revision });
check("client-without-revision-after-commit", servesClient(null, "opencode"), true);
check("committed-revision", state("committedRevision"), 1);
const second = plan<typeof first>("beginChange", { e: "ep", h: "opencode", c: "opencode" });
check("second-change", second, { revision: 2, previous: { opencode: 1, pi: 1 } });
plan("rollbackChange", { e: "ep", p: second.previous });
check("rollback-restores-the-revision", servesClient(1, "opencode"), true);
check("release-keeps-newer-revisions", plan("clearReleased", { h: "opencode", r: 0 }), false);
check("release-clears-the-harness", plan("clearReleased", { h: "opencode", r: 1 }), true);
check("release-is-for-one-harness", [serves("opencode"), serves("pi")], [true, false]);
check(
  "removed-endpoint-selects-blocked-agents",
  plan("releaseEndpointPlan", {
    e: "ep",
    a: [agent("a1", "opencode", "ep/model-a"), agent("a2", "pi", "ep/model-a"), agent("a3", "pi", "other/model-a")],
    x: { ep: "opencode" },
  }),
  [["pi", [agent("a2", "pi", "ep/model-a")]]],
);
plan("clearReleased", { h: "pi", r: 1 });

const modelA = model("ep/model-a");
const modelB = model("ep/model-b");
const gpt = model("gpt-5");
const usesB = agent("a1", "opencode", "ep/model-b");
check(
  "removed-model-moves-in-the-endpoint",
  plan("releaseModelsPlan", {
    e: "ep",
    r: ["model-b"],
    a: [usesB, agent("a2", "opencode", "ep/model-a")],
    m: [gpt, modelA, modelB],
  }),
  { r: [gpt, modelA], g: [{ h: "opencode", a: [usesB], t: modelA }] },
);
check(
  "last-removed-model-has-no-target",
  plan("releaseModelsPlan", { e: "ep", r: ["model-b"], a: [usesB], m: [gpt, modelB] }),
  { r: [gpt], g: [{ h: "opencode", a: [usesB], t: null }] },
);

const codex = [
  model("gpt-5", "codex", { name: "GPT-5", supportedReasoningEfforts: ["low", "high"] }),
  model("gpt-5-mini", "codex", { name: "GPT-5 mini", reasoningEffortConfigurable: false }),
];
const offList = (entry: Agent, payload: DynamicRecord = {}) =>
  plan<OffListEntry[]>("offListBatch", {
    p: "codex",
    a: [entry],
    m: codex,
    l: null,
    d: "gpt-5",
    x: {},
    c: {},
    ...payload,
  }).map((item) => item.p);
check("listed-model-stays", offList(agent("a1", "codex", "gpt-5")), []);
check("effort-variant", offList(agent("a1", "codex", "gpt-5-high")), [
  { v: true, b: false, t: { i: "gpt-5", e: "high" }, r: { provider: "codex", model: "gpt-5-high" } },
]);
check("unknown-model-uses-the-default", offList(agent("a1", "codex", "unknown-low", { providerAccountId: "work" })), [
  {
    v: false,
    b: true,
    t: { i: "gpt-5", e: "medium" },
    r: { provider: "codex", model: "unknown-low", providerAccountId: "work" },
  },
]);
check("other-provider-stays", offList(agent("a1", "claude", "unknown-low")), []);
check("unselected-agent-stays", offList(agent("a1", "codex", "unknown-low"), { l: ["a2"] }), []);
const account = agent("a1", "codex", "work-model", { providerAccountId: "work" });
check("account-model-stays", offList(account, { c: { work: [model("work-model", "codex")] } }), []);
check("unread-account-stays", offList(account, { c: { work: null } }), []);
check("removed-account-moves", offList(account, { c: { work: false } }).length, 1);
const has = (entry: Agent) => plan<boolean>("hasOffList", { p: "codex", a: [entry], m: codex, x: {}, c: {} });
check("has-off-list", [has(agent("a1", "codex", "gpt-5")), has(agent("a1", "codex", "old"))], [false, true]);

const twice = (modelId: string) =>
  plan<string[]>("unlistedTwicePlan", { p: "codex", a: [agent("a1", "codex", modelId)], m: codex, x: {}, c: {} });
check(
  "moves-only-after-the-same-model-is-absent-twice",
  [twice("old"), twice("old"), twice("older"), twice("gpt-5"), twice("older"), twice("older")],
  [[], ["a1"], [], [], [], ["a1"]],
);
call("customEndpointsState.drop", { instance });

const report = { ok: true, total: passed.length, passed };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: passed.length })}\n`);
