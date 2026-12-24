import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nullStructuredItemPaths, withSchemaTypes } from "../src/backend/agent/schema-typed-arguments";

const outDir = join(import.meta.dir, "..", ".openbot-build", "schema-typed-arguments-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean): void {
  results.push({ name, pass });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface TypedCase {
  readonly name: string;
  readonly args: DynamicRecord;
  readonly schema: DynamicRecord;
}

const typedCases: TypedCase[] = [
  {
    name: "scalars",
    args: { count: "42", ratio: "0.5", name: "x", flag: "true", maybe: "null" },
    schema: {
      type: "object",
      properties: {
        count: { type: "integer" },
        ratio: { type: "number" },
        name: { type: "string" },
        flag: { type: "boolean" },
        maybe: { type: ["string", "null"] },
      },
    },
  },
  {
    name: "null-type-only",
    args: { maybe: "null", word: "null" },
    schema: { type: "object", properties: { maybe: { type: "null" }, word: { type: "string" } } },
  },
  {
    name: "unsafe-integer-stays-text",
    args: { count: "9007199254740993", safe: "9007199254740991" },
    schema: { type: "object", properties: { count: { type: "integer" }, safe: { type: "integer" } } },
  },
  {
    name: "float-text-integer-only-stays",
    args: { a: "1.5", b: "2.0" },
    schema: { type: "object", properties: { a: { type: "integer" }, b: { type: "integer" } } },
  },
  {
    name: "number-formats",
    args: { a: "01", b: "1.", c: ".5", d: "-0.5e+2", e: "1e3", f: "-0", g: " 42 ", h: "0x10" },
    schema: {
      type: "object",
      properties: {
        a: { type: "number" },
        b: { type: "number" },
        c: { type: "number" },
        d: { type: "number" },
        e: { type: "integer" },
        f: { type: "number" },
        g: { type: "integer" },
        h: { type: "number" },
      },
    },
  },
  {
    name: "boolean-forms",
    args: { a: "true", b: "false", c: "True", d: " true " },
    schema: {
      type: "object",
      properties: { a: { type: "boolean" }, b: { type: "boolean" }, c: { type: "boolean" }, d: { type: "boolean" } },
    },
  },
  {
    name: "array-json-text",
    args: { tags: '["1", "2"]', bad: "[1,", mismatch: '{"a":1}' },
    schema: {
      type: "object",
      properties: {
        tags: { type: "array", items: { type: "integer" } },
        bad: { type: "array", items: { type: "integer" } },
        mismatch: { type: "array" },
      },
    },
  },
  {
    name: "object-json-text",
    args: { config: '{"enabled": "true", "level": "3"}', wrong: "[1]" },
    schema: {
      type: "object",
      properties: {
        config: { type: "object", properties: { enabled: { type: "boolean" }, level: { type: "integer" } } },
        wrong: { type: "object" },
      },
    },
  },
  {
    name: "nested-array-items",
    args: { matrix: [["1", "x"], ["2"]] },
    schema: {
      type: "object",
      properties: { matrix: { type: "array", items: { type: "array", items: { type: "integer" } } } },
    },
  },
  {
    name: "array-without-items-schema",
    args: { list: ["1", "true", null, 5] },
    schema: { type: "object", properties: { list: { type: "array" } } },
  },
  {
    name: "additional-false-keeps-unknown",
    args: { known: "42", extra: "42" },
    schema: {
      type: "object",
      properties: { known: { type: "integer" } },
      additionalProperties: false,
    },
  },
  {
    name: "additional-schema-converts-unknown",
    args: { known: "42", extra: "42" },
    schema: {
      type: "object",
      properties: { known: { type: "integer" } },
      additionalProperties: { type: "number" },
    },
  },
  {
    name: "no-properties-no-additional",
    args: { anything: "42", nested: { deep: "42" } },
    schema: { type: "object" },
  },
  {
    name: "empty-schema",
    args: { a: "42", b: ["1"] },
    schema: {},
  },
  {
    name: "anyof-scalar",
    args: { v: "true", n: "42", s: "keep" },
    schema: {
      type: "object",
      properties: {
        v: { anyOf: [{ type: "integer" }, { type: "boolean" }] },
        n: { oneOf: [{ type: "integer" }, { type: "boolean" }] },
        s: { anyOf: [{ type: "integer" }, { type: "boolean" }] },
      },
    },
  },
  {
    name: "anyof-object-branches",
    args: { item: { a: "1.5", b: "true", c: "x" } },
    schema: {
      type: "object",
      properties: {
        item: {
          anyOf: [
            { type: "object", properties: { a: { type: "number" } } },
            { type: "object", properties: { b: { type: "boolean" } } },
          ],
        },
      },
    },
  },
  {
    name: "type-array",
    args: { a: "42", b: "null", c: "word" },
    schema: {
      type: "object",
      properties: {
        a: { type: ["integer", "null"] },
        b: { type: ["integer", "null"] },
        c: { type: ["integer", "string"] },
      },
    },
  },
  {
    name: "already-typed-values",
    args: { n: 7, b: true, z: null, arr: ["1"], obj: { k: "9" } },
    schema: {
      type: "object",
      properties: {
        n: { type: "integer" },
        b: { type: "boolean" },
        z: { type: "string" },
        arr: { type: "array", items: { type: "integer" } },
        obj: { type: "object", properties: { k: { type: "integer" } } },
      },
    },
  },
];


const nullCases: TypedCase[] = [
  {
    name: "object-and-array-nulls",
    args: { addr: null, tags: null, name: null, count: null },
    schema: {
      type: "object",
      properties: {
        addr: { type: "object", properties: { city: { type: "string" } } },
        tags: { type: "array", items: { type: "string" } },
        name: { type: ["string", "null"] },
        count: { type: "integer" },
      },
    },
  },
  {
    name: "array-item-nulls",
    args: { list: [null, { city: null }, { city: "x" }, null] },
    schema: {
      type: "object",
      properties: {
        list: {
          type: "array",
          items: { type: "object", properties: { city: { type: "string" } } },
        },
      },
    },
  },
  {
    name: "deep-paths",
    args: { a: { b: [{ c: null }, { c: { d: null } }] } },
    schema: {
      type: "object",
      properties: {
        a: {
          type: "object",
          properties: {
            b: {
              type: "array",
              items: {
                type: "object",
                properties: {
                  c: { type: "object", properties: { d: { type: "array", items: { type: "string" } } } },
                },
              },
            },
          },
        },
      },
    },
  },
  {
    name: "unknown-property-null-ignored",
    args: { known: { inner: null }, mystery: null },
    schema: {
      type: "object",
      properties: { known: { type: "object", properties: { inner: { type: "array" } } } },
      additionalProperties: false,
    },
  },
  {
    name: "nullable-items-exempt",
    args: { list: [null, "x"], pair: [null] },
    schema: {
      type: "object",
      properties: {
        list: { type: "array", items: { type: ["string", "null"] } },
        pair: { type: "array", items: { type: "object" } },
      },
    },
  },
  {
    name: "anyof-items-null",
    args: { list: [null, { a: null }] },
    schema: {
      type: "object",
      properties: {
        list: {
          type: "array",
          items: {
            anyOf: [{ type: "object", properties: { a: { type: "array" } } }, { type: "null" }],
          },
        },
      },
    },
  },
  {
    name: "no-nulls",
    args: { a: "x", list: ["y"] },
    schema: {
      type: "object",
      properties: { a: { type: "string" }, list: { type: "array", items: { type: "string" } } },
    },
  },
];

const expectedTyped: Record<string, DynamicRecord> = {
  "scalars": {"count": 42, "ratio": 0.5, "name": "x", "flag": true, "maybe": "null"},
  "null-type-only": {"maybe": null, "word": "null"},
  "unsafe-integer-stays-text": {"count": "9007199254740993", "safe": 9007199254740991},
  "float-text-integer-only-stays": {"a": "1.5", "b": 2},
  "number-formats": {"a": "01", "b": "1.", "c": ".5", "d": -50, "e": 1000, "f": 0, "g": 42, "h": "0x10"},
  "boolean-forms": {"a": true, "b": false, "c": "True", "d": true},
  "array-json-text": {"tags": [1, 2], "bad": "[1,", "mismatch": "{\"a\":1}"},
  "object-json-text": {"config": {"enabled": true, "level": 3}, "wrong": "[1]"},
  "nested-array-items": {"matrix": [[1, "x"], [2]]},
  "array-without-items-schema": {"list": ["1", "true", null, 5]},
  "additional-false-keeps-unknown": {"known": 42, "extra": "42"},
  "additional-schema-converts-unknown": {"known": 42, "extra": 42},
  "no-properties-no-additional": {"anything": "42", "nested": {"deep": "42"}},
  "empty-schema": {"a": "42", "b": ["1"]},
  "anyof-scalar": {"v": true, "n": 42, "s": "keep"},
  "anyof-object-branches": {"item": {"a": "1.5", "b": "true", "c": "x"}},
  "type-array": {"a": 42, "b": null, "c": "word"},
  "already-typed-values": {"n": 7, "b": true, "z": null, "arr": [1], "obj": {"k": 9}},
  "object-and-array-nulls": {"addr": null, "tags": null, "name": null, "count": null},
  "array-item-nulls": {"list": [null, {"city": null}, {"city": "x"}, null]},
  "deep-paths": {"a": {"b": [{"c": null}, {"c": {"d": null}}]}},
  "unknown-property-null-ignored": {"known": {"inner": null}, "mystery": null},
  "nullable-items-exempt": {"list": [null, "x"], "pair": [null]},
  "anyof-items-null": {"list": [null, {"a": null}]},
  "no-nulls": {"a": "x", "list": ["y"]},
  "unicode-keys-and-values": { cantidad_año: 42, título: "¿Canción “ñ”? 😀 e\u0301", activo: true, etiquetas: ["ñ", "😀"] },
};
const expectedPaths: Record<string, string[]> = {
  "array-item-nulls": ["list.0", "list.3"],
  "nullable-items-exempt": ["pair.0"],
  "unicode-null-items": ["año.0", "año.2"],
};
const unicodeCases: TypedCase[] = [
  {
    name: "unicode-keys-and-values",
    args: {
      cantidad_año: "\u00a042\ufeff",
      título: "¿Canción “ñ”? 😀 e\u0301",
      activo: "\u00a0true",
      etiquetas: '["ñ","😀"]',
    },
    schema: {
      type: "object",
      properties: {
        cantidad_año: { type: "integer", description: "Número de años" },
        título: { type: "string" },
        activo: { type: "boolean" },
        etiquetas: { type: "array", items: { type: "string" } },
      },
    },
  },
  {
    name: "unicode-null-items",
    args: { año: [null, { título: "é" }, null] },
    schema: { type: "object", properties: { año: { type: "array", items: { type: "object" } } } },
  },
];

for (const entry of [...typedCases, ...nullCases, ...unicodeCases]) {
  const typed = expectedTyped[entry.name] ?? entry.args;
  const paths = expectedPaths[entry.name] ?? [];
  record(`typed:${entry.name}`, same(withSchemaTypes(entry.args, entry.schema), typed));
  record(`nullpaths:${entry.name}`, same(nullStructuredItemPaths(entry.args, entry.schema), paths));
}

const scalarCheck = withSchemaTypes(
  { count: "42", flag: "true", label: "keep" },
  {
    type: "object",
    properties: { count: { type: "integer" }, flag: { type: "boolean" }, label: { type: "string" } },
  },
);
record("direct:scalars", same(scalarCheck, { count: 42, flag: true, label: "keep" }));

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} schema-typed case(s) differ. See ${join(outDir, "report.json")}`);
}
