import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { extractJsonObject, StructuredOutputError } from "../src/backend/structured-output";

const { extractJsonObjectNative } = nativeInlineAdapter("structured-output", "openbot_native_structured_output_v1").api;
const NO_OBJECT = "The provider returned no JSON object.";
const one = { a: 1 };

function extract(response: string): unknown {
  try {
    return extractJsonObject(response);
  } catch (error) {
    if (!(error instanceof StructuredOutputError)) throw error;
    return error.message;
  }
}

const responses: readonly (readonly [response: string, expected: unknown])[] = [
  ['{"a":1}', one],
  ['```json\n{"a":1}\n```', one],
  ['```\n{"a":1}\n```', one],
  ['```JSON\n{"a":1}\n```', one],
  ['Here is the result: {"a": {"b": 2}} done', { a: { b: 2 } }],
  ['pre {"a": "} {"} post', { a: "} {" }],
  ['{"a":"b\\"c{}"}', { a: 'b"c{}' }],
  ["[1,2]", NO_OBJECT],
  ['{"a":}', NO_OBJECT],
  ["", NO_OBJECT],
  ['{"a":1} trailing', NO_OBJECT],
  ['{"a":{"b":[1,2,{"c":null}]},"d":true}', { a: { b: [1, 2, { c: null }] }, d: true }],
  ['{"a":1,"a":2}', { a: 2 }],
  ['{"a":9007199254740993}', { a: 2 ** 53 }],
  ['{"a":1e999}', NO_OBJECT],
  ['{"a":"\\ud800"}', { a: "\ufffd" }],
  ['{"a":"café"}', { a: "café" }],
  ['```json\n\n{"a":1}\n\n```', one],
  ['{"a": {"b":1}', NO_OBJECT],
  ['{"a":"\\\\"}', { a: "\\" }],
  ["no json here", NO_OBJECT],
  ['{"a":1} {"b":2}', NO_OBJECT],
  ['x {"a":1} y {"b":2}', one],
  ['````json\n{"a":1}\n````', one],
  ['```json{"a":1}```', one],
  ['{"a":"\\u12"}', NO_OBJECT],
  ['Aquí está:\u00a0{"acción":"canción ñ 😀","cita":"“sí”"} ¿vale?', { acción: "canción ñ 😀", cita: "“sí”" }],
];

const cases = [
  ...responses.map(([response, expected], index) => ({
    name: `extract-${index}`,
    run: () => extract(response),
    expected,
  })),
  { name: "direct-object", run: () => extractJsonObjectNative('{"a":1}'), expected: one },
  { name: "direct-null", run: () => extractJsonObjectNative("no json"), expected: null },
  { name: "direct-array-null", run: () => extractJsonObjectNative("[1,2]"), expected: null },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "structured-output-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} structured-output-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
