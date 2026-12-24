import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { hasSchemaLoop } from "../src/backend/mcp-schema-loops";

type DeepNode = { type: string } | { $ref: string } | { properties: { a: DeepNode } };

function deepChain(depth: number, end: DeepNode): DeepNode {
  let node = end;
  for (let index = 0; index < depth; index += 1) node = { properties: { a: node } };
  return node;
}

const definitionLoop = (name: string, reference: string) => ({
  definitions: { [name]: { type: "object", properties: { next: { $ref: `#/definitions/${reference}` } } } },
  $ref: `#/definitions/${reference}`,
});

const schemas: readonly (readonly [name: string, schema: unknown, expected: boolean])[] = [
  ["self-reference", { $ref: "#" }, true],
  ["direct-definitions-loop", definitionLoop("node", "node"), true],
  [
    "mutual-references",
    {
      definitions: {
        a: { properties: { b: { $ref: "#/definitions/b" } } },
        b: { properties: { a: { $ref: "#/definitions/a" } } },
      },
      $ref: "#/definitions/a",
    },
    true,
  ],
  [
    "diamond-no-loop",
    {
      definitions: { leaf: { type: "string" } },
      properties: { x: { $ref: "#/definitions/leaf" }, y: { $ref: "#/definitions/leaf" } },
    },
    false,
  ],
  ["recursive-ref-key", { $recursiveRef: "#" }, true],
  ["dynamic-ref-key", { $dynamicRef: "#" }, true],
  ["recursive-ref-nonstring", { $recursiveRef: 5 }, false],
  [
    "data-keys-ignored",
    { default: { $ref: "#" }, const: { $ref: "#" }, enum: [{ $ref: "#" }], examples: [{ $ref: "#" }] },
    false,
  ],
  ["schema-map-loop", { properties: { x: { properties: { y: { $ref: "#/properties/x" } } } } }, true],
  ["array-index-pointer", { allOf: [{ type: "string" }, { $ref: "#/allOf/0" }] }, false],
  ["array-target-not-record", { allOf: [{ properties: { z: { $ref: "#/allOf" } } }] }, false],
  ["escaped-slash-token", definitionLoop("a/b", "a~1b"), true],
  ["percent-encoded-token", definitionLoop("a b", "a%20b"), true],
  ["missing-ref", { $ref: "#/definitions/nope" }, false],
  ["external-ref", { $ref: "https://example.com/x.json" }, false],
  ["ref-to-nonrecord", { definitions: { x: "str" }, $ref: "#/definitions/x" }, false],
  ["string-root", "str", false],
  ["json-text-root", '{"$ref":"#"}', false],
  ["number-root", 42, false],
  ["null-root", null, false],
  ["missing-root", undefined, false],
  ["array-root", [{ $ref: "#" }], false],
  ["plain-schema", { type: "object", properties: { a: { type: "string" } } }, false],
  ["deep-chain", deepChain(300, { type: "string" }), false],
  ["deep-chain-loop", deepChain(100, { $ref: "#" }), true],
  ["nonascii", { description: "café", $ref: "#" }, true],
];

const cases = schemas.map(([name, schema, expected]) => ({ name, run: () => hasSchemaLoop(schema), expected }));

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "mcp-schema-loops-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} mcp-schema-loops-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
