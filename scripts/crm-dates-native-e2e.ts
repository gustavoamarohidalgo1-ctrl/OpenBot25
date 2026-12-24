import assert from "node:assert/strict";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import koffi from "koffi";
import { encodeCrmCursor, localCrmDate } from "../src/backend/crm/crm-store";
import { crmEncodeCursorJsonNative, operations as crmStoreOps, select } from "../src/backend/crm/crm-store-native";
import { nativeInlineAdapter, nativeLibraryPaths } from "../src/backend/native-request";

interface Case {
  name: string;
  run: () => unknown;
  expected: unknown;
}

const REFUSED = "refused";
const cases: Case[] = [];
const add = (name: string, run: () => unknown, expected: unknown): void => {
  cases.push({ name, run, expected });
};
const refusal = (run: () => unknown) => (): unknown => {
  try {
    return run();
  } catch (error) {
    return error instanceof Error && error.message === "Native operation is unavailable." ? REFUSED : error;
  }
};

add("local:padded", () => crmStoreOps.crmLocalDateNative(2026, 3, 5), "2026-03-05");
add("local:december", () => crmStoreOps.crmLocalDateNative(2026, 12, 25), "2026-12-25");
add("local:wired", () => localCrmDate(new Date(2026, 2, 5)), "2026-03-05");
add(
  "local:fractional",
  refusal(() => crmStoreOps.crmLocalDateNative(2026.5, 3, 5)),
  REFUSED,
);

const monthCases: [string, string, number, string | null][] = [
  ["same-month", "2026-03-15", 0, "2026-03-15"],
  ["forward", "2026-03-15", 2, "2026-05-15"],
  ["backward", "2026-03-15", -2, "2026-01-15"],
  ["december-to-january", "2026-12-15", 1, "2027-01-15"],
  ["january-backward", "2026-01-15", -1, "2025-12-15"],
  ["clamp-leap-february", "2024-01-31", 1, "2024-02-29"],
  ["clamp-nonleap-february", "2026-01-31", 1, "2026-02-28"],
  ["clamp-april", "2026-03-31", 1, "2026-04-30"],
  ["year-ceiling", "9999-12-15", 1, null],
  ["malformed-text", "not-a-date", 1, null],
  ["short-date", "2026-03", 1, null],
];
for (const [name, date, months, expected] of monthCases)
  add(`months:${name}`, () => crmStoreOps.crmAddMonthsNative(date, months), expected);
add(
  "months:fractional",
  refusal(() => crmStoreOps.crmAddMonthsNative("2026-03-15", 1.5)),
  REFUSED,
);
add(
  "months:nonascii",
  refusal(() => crmStoreOps.crmAddMonthsNative("café", 1)),
  REFUSED,
);
const nextPlanDueOn = (startsOn: string, lastDueOn: string, endsOn: string | null = null) => () =>
  select("nullableText", { op: "nextPlanDueOn", every: "month", startsOn, endsOn, lastDueOn });
add("plan:clamp-february", nextPlanDueOn("2026-01-31", "2026-01-31"), "2026-02-28");
add("plan:keeps-start-day", nextPlanDueOn("2026-01-31", "2026-02-28"), "2026-03-31");
add("plan:after-end", nextPlanDueOn("2026-01-31", "2026-01-31", "2026-02-01"), null);

add("cursor:string-key-json", () => crmEncodeCursorJsonNative(["2026-03-15", "abc"]), '["2026-03-15","abc"]');
add("cursor:number-key-json", () => crmEncodeCursorJsonNative(["2026-03-15", 42]), '["2026-03-15",42]');
add("cursor:escaping", () => crmEncodeCursorJsonNative(['a"b', "x\\y"]), '["a\\"b","x\\\\y"]');
add("cursor:wired-roundtrip", () => encodeCrmCursor(["2026-03-15", 42]), "WyIyMDI2LTAzLTE1Iiw0Ml0");
add("cursor:nonascii", () => crmEncodeCursorJsonNative(["café", "x"]), '["café","x"]');

const ownership = {
  kind: "plan-update",
  planSourcePresent: true,
  paymentSourcePresent: false,
  anyPaymentSourcePresent: false,
  linkedChange: false,
};
add("operation:known-key", () => crmStoreOps.knownErrorKeyNative("error.crm.badCursor"), true);
add("operation:unknown-key", () => crmStoreOps.knownErrorKeyNative("unknown"), false);
add("operation:fields", () => crmStoreOps.sourceOwnsNative(ownership), true);

const releaseFolder = resolve(import.meta.dirname, "../native/target/release");
const configuredPath = process.env.OPENBOT_NATIVE_REQUEST_PATH ?? "";
const libraryPath = nativeLibraryPaths("openbot_native", configuredPath).find(existsSync);
assert.ok(libraryPath, "The openbot_native library is missing. Build the native crates first.");
const library = koffi.load(libraryPath);
const text = koffi.disposable("str", library.func("void openbot_native_release_v1(void *)"));
const bind = library.func("openbot_native_bind_ascii_v1", "uint32_t", ["str", "str", "str", "str", "str"]);
const call = library.func("openbot_native_call_v1", text, ["uint32_t", "str", "str", "str", "str", "str"]);
const value = library.func("openbot_native_value_v1", text, ["uint32_t", "str", "str", "str", "str"]);
const shape = library.func("openbot_native_shape_v1", text, ["uint32_t", "str", "str", "str", "uint8_t", "str"]);
const decode = library.func("openbot_native_decode_v1", text, ["uint32_t", "str", "str", "str"]);
const matchesRecord = library.func("openbot_native_matches_record_v1", "uint8_t", ["str", "str"]);
const readDocument = library.func("openbot_native_read_document_v1", text, ["str"]);
const processReply = library.func("openbot_native_process_reply_v1", text, ["str"]);

const bindStem = (stem: string): number => bind(stem, "", "", releaseFolder, "");
const crm = bindStem("openbot_crm_dates");
const codeLogin = bindStem("openbot_cli_code_login");
add("binding:libraries", () => crm > 0 && codeLogin > 0 && crm !== codeLogin, true);
add("binding:same-library", () => bindStem("openbot_crm_dates") === crm, true);
add("binding:missing-library", () => bindStem("openbot_missing_library"), 0);
add("binding:bad-name", () => bindStem("../openbot_crm_dates"), 0);

add("document:precise", () => readDocument('object\n {"n":9007199254740993} '), '{"n":9007199254740993}');
add("document:read-array", () => readDocument("array\n[null,1]"), "[null,1]");
add("document:read-wrong-container", () => readDocument("array\n{}"), null);
add("document:trailing-data", () => readDocument("json\n{}{}"), null);

const processResult = (reply: string) => () => processReply(`databaseReadResult\n${reply}`);
add("process:result", processResult('{"ok":true,"result":{},"extra":42}'), '{"ok":true,"result":{}}');
add("process:error", processResult('{"ok":false,"message":"x"}'), '{"ok":false,"message":"x"}');
add("process:invalid-result", processResult('{"ok":true,"result":[]}'), null);
add("process:unknown-reply", () => processReply('unknownReply\n{"ok":true,"result":{}}'), null);

const recordCases: [string, string, unknown, number][] = [
  ["unknown", "UnknownRecord", {}, 0],
  ["optional", "FinishCheckGapInput", { verdict: "yes" }, 1],
  ["nullable", "FinishCheckGapInput", { verdict: "yes", missing: null }, 1],
  ["required", "FinishCheckGapInput", { missing: null }, 0],
  ["wrong-type", "FinishCheckGapInput", { verdict: "yes", missing: false }, 0],
  ["union-success", "DirectPageLimitNativeResult", { ok: true, limit: 10 }, 1],
  ["union-error", "DirectPageLimitNativeResult", { ok: false, error: "invalid" }, 1],
  ["wrong-branch", "DirectPageLimitNativeResult", { ok: false, limit: 10 }, 0],
  ["choice", "ChatEditActionNative", "undo", 1],
  ["invalid-choice", "ChatEditActionNative", "invalid", 0],
];
for (const [name, recordName, input, expected] of recordCases)
  add(`protocol:${name}`, () => matchesRecord(recordName, JSON.stringify(input)), expected);
add("protocol:invalid-json", () => matchesRecord("FinishCheckGapInput", "{"), 0);

const crmCall = (name: string, payload: string) => () => call(crm, "ascii", "crm/crm-store", name, payload, null);
add("operation:arguments", crmCall("knownErrorKeyNative", '{"0":"error.crm.badCursor"}'), "true");
add("operation:ownership", crmCall("sourceOwnsNative", JSON.stringify([ownership])), "true");
add("operation:unknown", crmCall("unknown", "[]"), null);
add("operation:bad-json", crmCall("knownErrorKeyNative", "{"), null);
add("operation:unbound", () => call(0, "ascii", "crm/crm-store", "knownErrorKeyNative", '["x"]', null), null);
add("operation:unknown-mode", () => call(crm, "utf16", "crm/crm-store", "knownErrorKeyNative", '["x"]', null), null);

const readList = (name: string, entries: readonly unknown[]) => () =>
  decode(crm, "ascii", name, JSON.stringify({ op: "jsonArray", text: JSON.stringify(entries) }));
const thread = { agentId: "a", threadId: "t" };
add("protocol:tuple", readList("setRequestHeaderEntriesNative", [["a", "b"]]), '[["a","b"]]');
add("protocol:short-tuple", readList("setRequestHeaderEntriesNative", [["a"]]), null);
add("protocol:long-tuple", readList("setRequestHeaderEntriesNative", [["a", "b", "c"]]), null);
add("protocol:unknown-response", readList("unknown", []), null);
add(
  "protocol:list-projection",
  readList("unclaimedThreadsNative", [{ ...thread, extra: true }]),
  '[{"threadId":"t","agentId":"a"}]',
);
add("protocol:invalid-list", readList("unclaimedThreadsNative", [thread, { agentId: "a" }]), null);

const project = (input: string, field: string, kind: string) => () => value(crm, "ascii", field, kind, input);
const date = JSON.stringify({ op: "addMonths", date: "2024-01-31", months: 1 });
const invalidDate = JSON.stringify({ op: "addMonths", date: "invalid", months: 1 });
const items = ["first", null, { id: 1 }, 42, false, ["nested"], "last", { id: 2 }];
const mixed = JSON.stringify({ op: "jsonArray", text: JSON.stringify(items) });
add("projection:date", project(date, "text", "text"), '"2024-02-29"');
add("projection:bad-json", project("{", "text", "text"), null);
add("projection:missing-field", project(date, "absent", "nullableText"), null);
add("projection:unknown-kind", project(date, "text", "unknown"), null);
add("projection:wrong-kind", project(date, "text", "number"), null);
add("projection:json-null", project(invalidDate, "text", "nullableText"), "null");
add("projection:reject-null", project(invalidDate, "text", "text"), null);
add("projection:strict-strings", project(mixed, "value", "strings"), null);
add("projection:strict-records", project(mixed, "value", "records"), null);
add("projection:filter-strings", project(mixed, "value", "filteredStrings"), '["first","last"]');
add("projection:filter-records", project(mixed, "value", "filteredRecords"), '[{"id":1},{"id":2}]');

const fields =
  (input: string, schema: string, field = "value", nullable = 0) =>
  () =>
    shape(crm, "ascii", field, schema, nullable, input);
const details = JSON.stringify({ op: "decodeDetails", value: { name: "Ada", count: 3, extra: "omit" } });
const count = '{"count":"integer"}';
add("shape:root", fields(date, '{"text":"text"}', ""), '{"text":"2024-02-29"}');
add("shape:nested", fields(details, count), '{"count":3}');
add("shape:missing-field", fields(details, '{"absent":"nullableText"}'), null);
add("shape:wrong-kind", fields(details, '{"count":"text"}'), null);
add("shape:bad-schema", fields(details, "{"), null);
add("shape:nullable", fields(invalidDate, count, "text", 1), "null");
add("shape:reject-null", fields(invalidDate, count, "text"), null);

const nested = (name: string, input: unknown, container: string) => () =>
  call(codeLogin, "utf8_growing", "agent/cli-code-login", name, JSON.stringify([input]), container);
const strip = (input: string, container: string) => nested("stripTerminalCodesNative", input, container);
const rows = '[{"id":"call-1","text":"café","isError":false}]';
const settings = '{"title":"A \\"quoted\\" title"}';
add("document:array", strip(rows, "array"), rows);
add("document:object", strip(settings, "object"), settings);
add("document:json-null", strip("null", "json"), "null");
add("document:reject-empty", strip("", "json"), null);
add("document:empty-as-null", strip("", "emptyAsNull"), "null");
add("document:empty-object", strip("{}", "emptyAsNull"), "{}");
add("document:empty-invalid", strip("{", "emptyAsNull"), null);
add("document:null-object", nested("codeAfterConfirmNative", [], "object"), "null");
add("document:null-wrong-type", strip("null", "object"), null);
add("document:wrong-container", strip(rows, "object"), null);
add("document:bad-json", strip("{", "json"), null);
add("document:non-text", nested("pasteSupportedNative", "darwin", "json"), null);
const codeLoginOps = nativeInlineAdapter("agent/cli-code-login", "openbot_native_cli_code_login_v1").api;
add(
  "document:empty-string",
  () => codeLoginOps.stripTerminalCodesNative.document<string>("emptyAsNull", '""'),
  "",
);
add("document:empty-binding", () => codeLoginOps.stripTerminalCodesNative.document<string>("emptyAsNull", ""), null);

const stripLong = (input: string, mode = "utf8_growing") => () => {
  const reply = value(codeLogin, mode, "value", "text", JSON.stringify({ op: "stripTerminalCodes", value: input }));
  return reply === null ? null : JSON.parse(reply) === input;
};
add("long-text:128k", stripLong("é".repeat(64 * 1024)), true);
add("long-text:1m", stripLong("é".repeat(512 * 1024)), true);
add("long-text:wide", stripLong("界".repeat(64 * 1024)), true);
add("long-text:ascii-mode", stripLong("é", "ascii"), null);

assert.ok(cases.length > 0, "This script has no cases.");
const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  return pass ? { name, pass } : { name, pass, actual, expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "crm-dates-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ...report, cases: results.filter((entry) => !entry.pass) })}\n`);
assert.equal(failed, 0, `${failed} crm-dates case(s) differ. See ${join(directory, "report.json")}`);
