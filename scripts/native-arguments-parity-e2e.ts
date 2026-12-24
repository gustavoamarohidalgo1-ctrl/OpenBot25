import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { delimiter, join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import koffi from "koffi";
import catalog from "../native/openbot-native/operations.json";
import protocol from "../native/openbot-native/protocol.json";
import queries from "../native/openbot-native/queries.json";
import { vaultRequestFormSpec } from "../src/backend/agent/prompts";
import { checkAgentParameters, checkAgentSql } from "../src/backend/agent-data/agent-database-rules";
import type { OperationGroup } from "../src/backend/native-operations-types";
import {
  createNativeRequest,
  nativeInlineAdapter,
  nativeLibrary,
  nativeLibraryPaths,
  nativeStringFilter,
} from "../src/backend/native-request";
import { acpLaunch, providerInitialState } from "../src/backend/provider-catalog";
import { compactDiscoveryTools } from "../src/backend/tool-descriptions";
import providerStates from "./fixtures/native-arguments-provider-states.json";

interface Case {
  name: string;
  run: () => unknown;
  expected: unknown;
}

interface Operation {
  op: string;
  unicodeOp?: string;
  args?: Record<string, { name: string }>;
  pick?: string[];
  nulls?: string[];
  posix?: boolean;
  guards?: Record<string, unknown>;
  preflight?: Record<string, unknown>;
  slots?: Record<string, Record<string, boolean>>;
}

const cases: Case[] = [];
const add = (name: string, run: () => unknown, expected: unknown): void => {
  cases.push({ name, run, expected });
};

const directory = resolve(import.meta.dirname, "../.openbot-build/native-arguments-parity-e2e");
mkdirSync(directory, { recursive: true });
const suffix = process.platform === "win32" ? ".dll" : process.platform === "darwin" ? ".dylib" : ".so";
const fixturePath = resolve(directory, `arguments-fixture${suffix}`);
const fixtureSource = join(import.meta.dirname, "native-arguments-fixture.rs");
const rustupHome =
  process.env.RUSTUP_HOME ??
  (process.env.PATH ?? "")
    .split(delimiter)
    .map((folder) => resolve(folder, "../../.rustup"))
    .find(existsSync);
execFileSync("rustc", ["--edition=2024", "--crate-type=cdylib", fixtureSource, "-o", fixturePath], {
  cwd: directory,
  env: rustupHome ? { ...process.env, RUSTUP_HOME: rustupHome } : process.env,
});
const fixture = koffi.load(fixturePath);
const lastInput = fixture.func("const char *openbot_arguments_fixture_last()");

const configuredPath = process.env.OPENBOT_NATIVE_REQUEST_PATH ?? "";
const libraryPath = nativeLibraryPaths("openbot_native", configuredPath).find(existsSync);
assert.ok(libraryPath, "The openbot_native library is missing. Build the native crates first.");
const library = koffi.load(libraryPath);
const text = koffi.disposable("str", library.func("void openbot_native_release_v1(void *)"));
const bind = library.func("openbot_native_bind_ascii_v1", "uint32_t", ["str", "str", "str", "str", "str"]);
const call = library.func("openbot_native_call_v1", text, ["uint32_t", "str", "str", "str", "str", "str"]);
const fixtureId = bind("openbot_arguments_fixture", fixturePath, "", "", "");
assert.ok(fixtureId > 0, "The argument fixture did not load.");

const NAMED_SAMPLES = new Map<unknown, unknown>([
  ["nonnegative", 3],
  ["isInteger", -2],
  ["isFinite", 1.25],
  ["string", "text"],
  ["boolean", false],
  ["isOptionalScalar", null],
  ["nullableString", null],
  ["optionalNullableString", null],
  ["isDynamicRecord", { key: "value" }],
  ["isPlainJsonValue", { key: ["value", 1, null] }],
  ["isJsonValue", { key: ["value", 1, null] }],
  ["finiteNumbers", [1, 2.5]],
  ["stringArray", ["one", "two"]],
]);
const UNCHECKED_RULES = new Set<unknown>(["isPlainJsonValue", "isJsonValue", "finiteNumbers"]);
const LEAF_SAMPLES = new Map<string, unknown>([
  ["text", "text"],
  ["boolean", false],
  ["number", 1.5],
  ["finite", 1.25],
  ["integer", -2],
  ["nonnegative", 3],
  ["nullableText", null],
  ["nullableNumber", null],
  ["strings", ["one"]],
  ["array", [1]],
  ["record", { key: "value" }],
  ["input", { key: "value" }],
  ["true", true],
  ["false", false],
  ["null", null],
]);
const records: Record<string, unknown> = protocol.records;

function onlyEntry(schema: unknown): [string, unknown] {
  assert.ok(schema !== null && typeof schema === "object", "A schema is not an object.");
  const [entry, ...others] = Object.entries(schema);
  assert.ok(entry && others.length === 0, "A schema has no single kind.");
  return entry;
}

const entriesOf = (value: unknown): [string, unknown][] => Object.entries(Object(value));

function sampleOf(schema: unknown): unknown {
  const [kind, argument] = onlyEntry(schema);
  if (kind === "nullable") return null;
  if (kind === "readonly" || kind === "optional") return sampleOf(argument);
  if (kind === "choice") return entriesOf(argument)[0]?.[0];
  if (kind === "constant") return Number(entriesOf(argument)[0]?.[0]);
  if (kind === "named") return sampleOf(records[entriesOf(argument)[0]?.[0] ?? ""]);
  if (kind === "union") return sampleOf(entriesOf(argument)[0]?.[1]);
  if (kind === "list" || kind === "readonlyList") return [sampleOf(argument)];
  if (kind === "tuple" || kind === "readonlyTuple") return entriesOf(argument).map(([, item]) => sampleOf(item));
  if (kind === "dictionary") return { key: sampleOf(argument) };
  if (kind === "shape" || kind === "readonlyShape" || kind === "retain")
    return Object.fromEntries(entriesOf(argument).map(([key, item]) => [key, sampleOf(item)]));
  assert.ok(LEAF_SAMPLES.has(kind), `The schema kind ${kind} has no sample.`);
  return LEAF_SAMPLES.get(kind);
}

const sampleFor = (rule: unknown): unknown => (typeof rule === "string" ? NAMED_SAMPLES.get(rule) : sampleOf(rule));

function wrongFor(rule: unknown): unknown {
  if (rule === "stringArray") return [1];
  if (typeof rule === "string") return [];
  const [kind, argument] = onlyEntry(rule);
  return kind === "text" || (kind === "nullable" && onlyEntry(argument)[0] === "text") ? [] : "wrong";
}

const plainSample = (key: string, index: number): unknown =>
  [`${key} 🐚`, null, false, 0, { key }, [index]][index % 6];

const PLAIN_RECORD = { first: "á 🐚", second: null, third: [1, { key: false }] };
const counts = { named: 0, picked: 0, records: 0, slots: 0, guards: 0, omissions: 0, skipped: 0 };
const send = (group: string, name: string, payload: unknown) => (): unknown => {
  const reply = call(fixtureId, "utf8_growing", group, name, JSON.stringify(payload), null);
  return { reply, input: lastInput() };
};
const MARK = '{"op":"mark"}';
const value = library.func("openbot_native_value_v1", text, ["uint32_t", "str", "str", "str", "str"]);
const markInput = () => value(fixtureId, "utf8_growing", "value", "text", MARK);
const inputOf = (group: string, name: string, payload: unknown) => (): unknown => {
  markInput();
  send(group, name, payload)();
  return lastInput();
};
const refusedInput = (group: string, name: string, payload: unknown) => (): unknown => {
  markInput();
  return send(group, name, payload)();
};
process.env.OPENBOT_ARGUMENTS_FIXTURE_PATH = fixturePath;
const productRequest = createNativeRequest("openbot_arguments_fixture", "utf8_growing");
const isOperationGroup = (group: string): group is OperationGroup => Object.hasOwn(catalog, group);
const orderedFieldsInput = (group: string, name: string, values: unknown[]) => (): unknown => {
  if (!isOperationGroup(group)) throw new Error(`The catalog has no group ${group}.`);
  markInput();
  Reflect.get(productRequest.operations(group), name).from(...values);
  return lastInput();
};

const operations: Record<string, Record<string, Operation>> = catalog;
for (const [group, entries] of Object.entries(operations)) {
  for (const [name, spec] of Object.entries(entries)) {
    const label = `${group}.${name}`;
    if (spec.posix && process.platform === "win32") {
      counts.skipped++;
      continue;
    }
    const rules = new Map([...entriesOf(spec.preflight), ...entriesOf(spec.guards)]);
    const nulls = new Set(spec.nulls);
    const defaults = (keys: string[]) =>
      Object.fromEntries(keys.filter((key) => nulls.has(key)).map((key) => [key, null]));
    let valid: unknown[];
    if (spec.args) {
      const keys = Object.values(spec.args).map((entry) => entry.name);
      valid = keys.map((key, index) => {
        const rule = rules.get(String(index));
        if (rule !== undefined) return sampleFor(rule);
        return index === 0 && spec.unicodeOp ? "café" : plainSample(key, index);
      });
      const fields = Object.fromEntries(keys.map((key, index) => [key, valid[index]]));
      const expected = JSON.stringify({ op: spec.unicodeOp ?? spec.op, ...fields });
      add(`${label} ordered`, inputOf(group, name, valid), expected);
      add(`${label} indexed`, inputOf(group, name, Object.fromEntries(valid.entries())), expected);
      add(`${label} extra`, inputOf(group, name, [...valid, "extra"]), expected);
      if (rules.size === 0) {
        add(`${label} omitted`, inputOf(group, name, {}), JSON.stringify({ op: spec.op, ...defaults(keys) }));
        counts.omissions++;
      }
      counts.named++;
    } else if (spec.pick) {
      const rule = rules.get("0");
      const sample = rule === undefined ? {} : Object(sampleFor(rule));
      const fields = Object.fromEntries(
        spec.pick.map((key, index) => [key, key in sample ? sample[key] : plainSample(key, index)]),
      );
      const record = rule === undefined ? { extra: true, ...fields } : { ...sample, ...fields };
      valid = [record];
      add(`${label} picked`, inputOf(group, name, valid), JSON.stringify({ op: spec.op, ...fields }));
      counts.picked++;
    } else {
      const rule = rules.get("0");
      const record = rule === undefined ? PLAIN_RECORD : sampleFor(rule);
      valid = [record];
      const fields = record !== null && typeof record === "object" && !Array.isArray(record) ? record : {};
      add(`${label} record`, inputOf(group, name, valid), JSON.stringify({ op: spec.op, ...fields }));
      counts.records++;
      if (spec.slots) {
        const names = Object.values(spec.slots).flatMap(Object.keys);
        const values = names.map((key, index) => [key, null, false, 0, "á"][index % 5]);
        const slotFields = Object.fromEntries(names.map((key, index) => [key, values[index]]));
        const expected = JSON.stringify({ op: spec.op, ...slotFields });
        add(`${label} slots by name`, inputOf(group, name, [slotFields]), expected);
        add(`${label} slots in order`, orderedFieldsInput(group, name, values), expected);
        counts.slots++;
      }
    }
    for (const [index, rule] of rules) {
      if (UNCHECKED_RULES.has(rule)) continue;
      const wrong = valid.with(Number(index), wrongFor(rule));
      add(`${label} refuses argument ${index}`, refusedInput(group, name, wrong), { reply: null, input: MARK });
      counts.guards++;
    }
  }
}
for (const kind of ["named", "picked", "records", "slots", "guards", "omissions"] as const)
  assert.ok(counts[kind] > 0, `The catalog gave no ${kind} case.`);
add("operation unknown", refusedInput("missing", "absent", []), { reply: null, input: MARK });
add("operation unknown name", refusedInput("crm/crm-store", "absent", []), { reply: null, input: MARK });

const agentTables = nativeInlineAdapter("agent-data/agent-tables-sql", "openbot_native_agent_tables_sql_v1").api;
add("agent table quote", () => agentTables.agentTableQuoteAllNative('a"b'), 'a""b');
const sqlCases: [string, string, boolean][] = [
  ["one statement", "SELECT ?", true],
  ["trailing statement", "SELECT 1; SELECT 2", false],
  ["unterminated text", "SELECT 'a", false],
];
for (const [name, sql, expected] of sqlCases) add(`agent sql ${name}`, () => checkAgentSql(sql, "read").ok, expected);
add("agent sql one placeholder", () => checkAgentParameters([1], "SELECT ?").ok, true);
add("agent sql missing parameter", () => checkAgentParameters([], "SELECT ?").ok, false);

const { abandonStartDecisionNative, pumpDecisionNative } = nativeInlineAdapter(
  "agent-data/agent-database-supervisor",
  "openbot_native_agent_database_supervisor_v1",
).api;
const flags = { guardBlocked: false, waitingToRetry: false, hostReady: true, nextPresent: true, timedOut: false };
for (const [change, code] of [
  [{}, "proceed"],
  [{ timedOut: true }, "timedOut"],
  [{ nextPresent: false }, "noNext"],
  [{ hostReady: false }, "hostNotReady"],
  [{ waitingToRetry: true }, "settleAllFailed"],
  [{ guardBlocked: true }, "guardReturn"],
] as const)
  add(`supervisor pump ${code}`, () => pumpDecisionNative({ ...flags, ...change })?.code, code);
const failedStart = {
  generationMatches: true,
  disposed: false,
  nextFailures: 4,
  baseDelayMs: 50,
  maxDelayMs: 180,
};
const abandonStart = (change: Partial<typeof failedStart>) => () => {
  const decision = abandonStartDecisionNative({ ...failedStart, ...change });
  return [decision?.proceed, decision?.retryAfterMs];
};
add("supervisor retry limit", abandonStart({}), [true, 180]);
add("supervisor first retry", () => abandonStart({ nextFailures: 1 })()[1], 0);
add("supervisor second retry", () => abandonStart({ nextFailures: 2 })()[1], 50);
add("supervisor third retry", () => abandonStart({ nextFailures: 3 })()[1], 100);
add("supervisor old generation", () => abandonStart({ generationMatches: false })()[0], false);
add("supervisor disposed", () => abandonStart({ disposed: true })()[0], false);

const stateNames = [
  "acpTurn",
  "acpThread",
  "acpReplay",
  "acpDaemonThread",
  "piTurn",
  "claudeTurn",
  "claudeThread",
  "runningTurn",
  "voiceSession",
] as const;
const markCollections = (state: object): object =>
  Object.fromEntries(
    Object.entries(state).map(([key, value]) => {
      if (value instanceof Map) return [key, value.size === 0 ? { map: true } : value];
      if (value instanceof Set) return [key, value.size === 0 ? { set: true } : value];
      return [key, value];
    }),
  );
add("provider state names", () => stateNames.toSorted(), Object.keys(providerStates).toSorted());
for (const name of stateNames) {
  add(`provider state ${name}`, () => markCollections(providerInitialState(name)), providerStates[name]);
  add(
    `provider state ${name} is not shared`,
    () => {
      const second: unknown[] = Object.values(providerInitialState(name));
      return Object.values(providerInitialState(name)).some(
        (value, index) => value !== null && typeof value === "object" && value === second[index],
      );
    },
    false,
  );
}
add("acp launch opencode agent", () => acpLaunch("opencode", "agent"), {
  argv: ["acp"],
  encodesModelIds: "afterProvider",
});
add("acp launch opencode profile", () => acpLaunch("opencode", "profile"), {
  argv: ["acp"],
  profileGeneration: true,
  encodesModelIds: "afterProvider",
});
add("acp launch antigravity agent", () => acpLaunch("antigravity", "agent"), { argv: ["acp"] });
add("acp launch antigravity profile", () => acpLaunch("antigravity", "profile"), {
  argv: ["acp"],
  profileGeneration: true,
});

const readRows = nativeStringFilter("openbot_native_read_rows_v1");
const rows = (operation: string, input: unknown[]) => () => readRows(JSON.stringify([operation, input]));
const turns = [
  { thread_id: "a", turn_id: "1" },
  { thread_id: "b", turn_id: "2" },
  { thread_id: "a", turn_id: "3" },
];
const replies = [
  ["a", "b"],
  ["b", "c"],
  ["d", "c"],
];
add("rows running turns", rows("runningTurns", turns), '[["a",["1","3"]],["b",["2"]]]');
add("rows reply ids", rows("replyIds", replies), '["c"]');
add(
  "rows usage slots",
  rows("usageSlots", [900000, 0, 1, 900000, -1, -899999, 900000]),
  "[0,0,2,3,3,2]",
);
add("rows usage slots without a step", rows("usageSlots", [0, 999]), null);

const readQuery = nativeStringFilter("openbot_native_read_query_v1");
const queryDigest = createHash("sha256").update(JSON.stringify(queries)).digest("hex");
const ordered = queries["conversationQueries.orderedThreadMessages"];
const filter = "AND message_id = ?";
const fragments = new Map([
  ["source", ordered.lines.join("\n")],
  ["keys", "group_start, group_first, group_id, turn_rank, created_at, ordinal, message_id"],
  [
    "desc",
    "group_start DESC, group_first DESC, group_id DESC, turn_rank DESC, created_at DESC, ordinal DESC, message_id DESC",
  ],
  ["filter", filter],
]);
let orderedQueries = 0;
for (const [key, query] of Object.entries(queries)) {
  if (!("order" in query)) continue;
  const expected = query.lines
    .join("\n")
    .replace(/@\{(\d+)\}/gu, (_, slot: string) => fragments.get(query.order[Number(slot)] ?? "") ?? "");
  add(`ordered query ${key}`, () => readQuery(JSON.stringify([queryDigest, `ordered:${key}`, [filter]])), expected);
  orderedQueries++;
}
assert.ok(orderedQueries > 0, "The query catalog has no ordered query.");
add(
  "ordered query with an old catalog",
  () => readQuery(JSON.stringify(["old", "ordered:conversationQueries.pageCursor", [filter]])),
  null,
);

const writerFields = nativeStringFilter("openbot_native_writer_fields_v1");
add("writer fields", () => writerFields(JSON.stringify(protocol.records.PersistConversationChangesNativeInput)), [
  '[["agentId","required"],["threadId","required"],["activeTurnId","required"],["changedMessages","required"],',
  '["removedMessageIds","emptyList"],["deletedMessageIds","emptyList"],["eventType","required"],["detail","null"],',
  '["commandId","required"],["commandIdGenerated","required"],["now","required"]]',
].join(""));

const delivery = nativeLibrary("agent/delivery-prompts");
const taggedText = "@[One](agent:one) @[Two](agent:two) @[Two](agent:two) @[Three](agent:three) @[Page](tab:7)";
add(
  "tag positions of other agents",
  () => delivery.read("records", { op: "tagPositions", recipient: "one", text: taggedText }),
  [
    { kind: "agent", id: "two", name: "Two", start: 18, end: 35 },
    { kind: "agent", id: "three", name: "Three", start: 54, end: 75 },
  ],
);
add(
  "tag positions of places",
  () => delivery.read("records", { op: "tagPositions", recipient: null, text: taggedText }),
  [{ kind: "tab", id: "7", name: "Page", start: 76, end: 90 }],
);
add("vault form", () => vaultRequestFormSpec({ kind: "login", title: "Login", website: "example.com" }), {
  type: "form",
  title: "Login",
  fields: [
    { id: "website", kind: "text", label: "Website", value: "example.com", required: true },
    { id: "username", kind: "text", label: "Username or email" },
    { id: "password", kind: "text", label: "Password", secret: true, required: true },
  ],
  submit: "Save to Vault",
});
add("compact tools", () => compactDiscoveryTools(), [
  {
    type: "function",
    name: "tool_search",
    description: "Find catalog tools by keywords.",
    inputSchema: { type: "object", properties: { query: { type: "string" } }, required: ["query"] },
  },
  {
    type: "function",
    name: "tool_describe",
    description: "Get catalog tool schemas.",
    inputSchema: {
      type: "object",
      properties: { names: { type: "array", items: { type: "string" } } },
      required: ["names"],
    },
  },
  {
    type: "function",
    name: "tool_call",
    description: "Run a catalog tool.",
    inputSchema: {
      type: "object",
      properties: {
        name: { type: "string" },
        arguments: { anyOf: [{ type: "object", properties: {}, additionalProperties: {} }, { type: "string" }] },
      },
      required: ["name"],
    },
  },
]);

assert.ok(cases.length > 0, "This script has no cases.");
const failures = cases.flatMap(({ name, run, expected }) => {
  const actual = run();
  return isDeepStrictEqual(actual, expected) ? [] : [{ name, actual, expected }];
});
const report = { total: cases.length, failed: failures.length, counts, orderedQueries, failures };
writeFileSync(resolve(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ...report, failures: failures.slice(0, 20) })}\n`);
assert.equal(failures.length, 0, `${failures.length} native-arguments case(s) differ. See ${directory}/report.json`);
