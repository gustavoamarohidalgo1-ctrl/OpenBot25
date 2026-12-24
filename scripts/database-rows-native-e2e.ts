import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  checkedColumn,
  databaseRow,
  databaseRows,
  decodeConversationThreadRow,
  decodeThreadAgentRow,
  errorCode,
  objectValue,
  optionalNumberColumn,
  optionalStringColumn,
  placeholders,
  readColumns,
  requiredEventRow,
  requiredNumberColumn,
  requiredStringColumn,
} from "../src/backend/database/database-rows";

const outDir = join(import.meta.dir, "..", ".openbot-build", "database-rows-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function outcome(run: () => unknown): string {
  try {
    return `ok:${JSON.stringify(run())}`;
  } catch (error) {
    return `err:${error instanceof Error ? error.message : "unknown"}`;
  }
}

interface ShapeCase {
  readonly name: string;
  readonly value: unknown;
  readonly expected: string;
}

const shapeCases: ShapeCase[] = [
  { name: "record", value: { a: 1 }, expected: "record" },
  { name: "array", value: [1, 2], expected: "array" },
  { name: "null", value: null, expected: "other" },
  { name: "string", value: "x", expected: "other" },
  { name: "number", value: 7, expected: "other" },
  { name: "undefined", value: undefined, expected: "other" },
];

interface ColumnCase {
  readonly name: string;
  readonly row: DynamicRecord;
  readonly kindExpected: string;
}

const columnCases: ColumnCase[] = [
  { name: "string", row: { a: "text" }, kindExpected: "string" },
  { name: "number", row: { a: 42 }, kindExpected: "number" },
  { name: "null-value", row: { a: null }, kindExpected: "null" },
  { name: "boolean", row: { a: true }, kindExpected: "boolean" },
  { name: "missing", row: {}, kindExpected: "null" },
  { name: "array-value", row: { a: [1] }, kindExpected: "other" },
];

record("wired:required-string-ok", outcome(() => requiredStringColumn({ a: "text" }, "a")) === 'ok:"text"', true);
record(
  "wired:required-string-bad",
  outcome(() => requiredStringColumn({ a: 5 }, "a")) === "err:Invalid SQLite column a.",
  true,
);
record("wired:required-number-ok", outcome(() => requiredNumberColumn({ a: 42 }, "a")) === "ok:42", true);
record("wired:optional-string-null", outcome(() => optionalStringColumn({ a: null }, "a")) === "ok:null", true);
record("wired:optional-string-missing", outcome(() => optionalStringColumn({}, "a")) === "ok:null", true);
record(
  "wired:optional-number-bad",
  outcome(() => optionalNumberColumn({ a: "x" }, "a")) === "err:Invalid SQLite column a.",
  true,
);
record(
  "wired:checked-column-ok",
  outcome(() => checkedColumn({ a: "ready" }, "a", ["ready", "busy"] as const)) === 'ok:"ready"',
  true,
);
record(
  "wired:checked-column-bad",
  outcome(() => checkedColumn({ a: "other" }, "a", ["ready", "busy"] as const)) === "err:Invalid SQLite column a.",
  true,
);
record(
  "wired:event-row-bad-first-column",
  outcome(() => requiredEventRow({ sequence: "x", event_type: 1, occurred_at: "t", payload_json: "{}" })) ===
    "err:Invalid SQLite column sequence.",
  true,
);
record("wired:thread-row-null", outcome(() => decodeConversationThreadRow(null)) === "ok:null", true);
record(
  "wired:thread-row-bad-active",
  outcome(() => decodeConversationThreadRow({ active_turn_id: 5, last_event_sequence: 9 })) ===
    "err:Invalid SQLite column active_turn_id.",
  true,
);
record(
  "wired:agent-row-ok",
  outcome(() => decodeThreadAgentRow({ agent_id: "agent-1" })) === 'ok:{"agent_id":"agent-1"}',
  true,
);
record(
  "wired:rows-bad-index",
  outcome(() => databaseRows([{ a: 1 }, "x"])) === "err:Invalid SQLite row at index 1.",
  true,
);
record("wired:rows-not-array", outcome(() => databaseRows({ a: 1 })) === "err:Invalid SQLite result set.", true);
record("wired:placeholders", outcome(() => placeholders([1, 2, 3])) === 'ok:"?, ?, ?"', true);
record("wired:error-code", outcome(() => errorCode({ code: "SQLITE_BUSY" })) === 'ok:"SQLITE_BUSY"', true);
record(
  "wired:row-and-object-value",
  outcome(() => databaseRow({ a: 1 }) !== null && objectValue([1]) === null) === "ok:true",
  true,
);
record("wired:nonascii-value-fallback", outcome(() => requiredStringColumn({ a: "café" }, "a")) === 'ok:"café"', false);

const missingKind = (run: () => unknown) => outcome(run).startsWith("err:Invalid SQLite column a.");
for (const entry of shapeCases) record(`shape:${entry.name}`, (databaseRow(entry.value) !== null) === (entry.expected === "record"), true);
for (const { name, row, kindExpected } of columnCases) {
  const text = outcome(() => optionalStringColumn(row, "a"));
  const number = outcome(() => optionalNumberColumn(row, "a"));
  const isNull = text === "ok:null" && number === "ok:null";
  const actual = isNull ? "null" : text.startsWith("ok:") ? "string" : number.startsWith("ok:") ? "number" : "other";
  record(`column:${name}`, actual === (kindExpected === "boolean" ? "other" : kindExpected), true);
  record(`column:required:${name}`, missingKind(() => requiredStringColumn(row, "a")) === (kindExpected !== "string"), true);
}
const event = { sequence: 3, event_type: "thread.started", occurred_at: "2026-01-01T00:00:00.000Z", payload_json: "{}" };
for (const [name, run, expected] of [
  ["eventrow:valid", () => requiredEventRow(event), `ok:${JSON.stringify(event)}`],
  ["eventrow:bad-event-type", () => requiredEventRow({ ...event, event_type: 1 }), "err:Invalid SQLite column event_type."],
  [
    "eventrow:missing-payload",
    () => requiredEventRow({ sequence: 1, event_type: "e", occurred_at: "t" }),
    "err:Invalid SQLite column payload_json.",
  ],
  [
    "threadrow:valid-null-active",
    () => decodeConversationThreadRow({ active_turn_id: null, last_event_sequence: 9 }),
    'ok:{"active_turn_id":null,"last_event_sequence":9}',
  ],
  [
    "threadrow:bad-last",
    () => decodeConversationThreadRow({ active_turn_id: "t", last_event_sequence: "x" }),
    "err:Invalid SQLite column last_event_sequence.",
  ],
  ["agentrow:bad", () => decodeThreadAgentRow({ agent_id: 5 }), "err:Invalid SQLite column agent_id."],
  ["placeholders:zero", () => placeholders([]), 'ok:""'],
  ["placeholders:one", () => placeholders([1]), 'ok:"?"'],
  ["placeholders:five", () => placeholders([1, 2, 3, 4, 5]), 'ok:"?, ?, ?, ?, ?"'],
  ["errorcode:null-code", () => errorCode({ code: null }), "ok:null"],
  ["errorcode:number-code", () => errorCode({ code: 5 }), "ok:null"],
  ["errorcode:not-record", () => errorCode("boom"), "ok:null"],
  ["errorcode:array", () => errorCode([{ code: "x" }]), "ok:null"],
] as const)
  record(name, outcome(run) === expected, true);

const wait = {
  wait_id: "wait",
  agent_id: "agent",
  note: "ready",
  request_delivery_id: "delivery",
  request_text: "continue",
  routine_id: null,
  created_at: "2026-12-11",
  woken_at: null,
  wake_delivery_id: null,
};
const projection = readColumns(wait, "columns.toWait");
record(
  "columns:wait",
  projection.id === "wait" && projection.requestMessageId === "delivery" && projection.wokenAt === null,
  true,
);
record(
  "columns:first-invalid",
  outcome(() => readColumns({ ...wait, agent_id: 42, note: null }, "columns.toWait")) ===
    "err:Native operation is unavailable.",
  false,
);
record("columns:unicode", readColumns({ ...wait, note: "café" }, "columns.toWait").note === "café", false);
record(
  "disabled-env:wired-still-works",
  outcome(() => requiredStringColumn({ a: "text" }, "a")) === 'ok:"text"',
  false,
);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} database rows case(s) differ. See ${join(outDir, "report.json")}`);
}
