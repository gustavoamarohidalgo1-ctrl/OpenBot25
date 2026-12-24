import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { z } from "zod";
import { advertisedJsonSchema } from "../src/backend/agent/advertised-json-schema";
import { nativeStringFilter } from "../src/backend/native-request";

const compactSchema = nativeStringFilter("openbot_native_advertised_json_schema_v1");
const compact = (input: unknown): unknown => JSON.parse(compactSchema(JSON.stringify(input)) ?? "null");

const outDir = join(import.meta.dir, "..", ".openbot-build", "advertised-json-schema-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const zodCases: Array<{ name: string; schema: z.ZodType }> = [
  {
    name: "constrained-strings",
    schema: z.object({ name: z.string().min(1).max(50), bio: z.string().regex(/^a/u) }),
  },
  {
    name: "numbers",
    schema: z.object({ count: z.number().int().min(0).max(10), ratio: z.number(), step: z.number().multipleOf(2) }),
  },
  {
    name: "array-and-enum",
    schema: z.object({
      tags: z
        .array(z.enum(["a", "b"]))
        .min(1)
        .max(5),
      mode: z.enum(["x", "y"]),
    }),
  },
  {
    name: "nested-optional",
    schema: z.object({ user: z.object({ id: z.string(), admin: z.boolean().optional() }), active: z.boolean() }),
  },
  {
    name: "strict-object",
    schema: z.strictObject({ a: z.string(), b: z.number() }),
  },
  {
    name: "literal-union",
    schema: z.object({ choice: z.union([z.literal("a"), z.literal("b")]), fixed: z.literal("only") }),
  },
  {
    name: "tagged-union",
    schema: z.union([
      z.strictObject({ kind: z.literal("cat"), meows: z.boolean() }),
      z.strictObject({ kind: z.literal("dog"), barkVolume: z.number() }),
    ]),
  },
  {
    name: "plain-union",
    schema: z.union([z.string(), z.number(), z.boolean()]),
  },
  {
    name: "defaults",
    schema: z.object({ level: z.number().default(3), label: z.string().default("hi") }),
  },
  {
    name: "array-of-objects",
    schema: z.object({ scores: z.array(z.object({ k: z.string(), v: z.number() })) }),
  },
  {
    name: "spanish",
    schema: z.object({ año: z.string().min(1).default("café 😀").describe("La “canción”\u00a0de José") }),
  },
];

for (const entry of zodCases) {
  const jsonSchema = z.toJSONSchema(entry.schema, { target: "draft-7", unrepresentable: "any" });
  record(`zod:${entry.name}`, same(advertisedJsonSchema(entry.schema), compact(jsonSchema)), true);
}

interface DirectCase {
  readonly name: string;
  readonly input: unknown;
  readonly expected: unknown;
}

const directCases: DirectCase[] = [
  {
    name: "validation-keys-removed",
    input: {
      $schema: "http://json-schema.org/draft-07/schema#",
      type: "object",
      properties: {
        a: { type: "string", pattern: "^x", minLength: 2, default: "hi", examples: ["x"] },
        b: { type: "integer", minimum: 0 },
      },
      required: ["a"],
      additionalProperties: false,
    },
    expected: {
      type: "object",
      properties: {
        a: { type: "string", default: "hi", examples: ["x"] },
        b: { type: "integer" },
      },
      required: ["a"],
      additionalProperties: false,
    },
  },
  {
    name: "anyof-dedup-unwrap",
    input: { anyOf: [{ type: "string" }, { type: "string" }] },
    expected: { type: "string" },
  },
  {
    name: "anyof-bare-flatten",
    input: { anyOf: [{ anyOf: [{ type: "string" }, { type: "number" }] }, { type: "boolean" }] },
    expected: { anyOf: [{ type: "string" }, { type: "number" }, { type: "boolean" }] },
  },
  {
    name: "anyof-single-unwrap-with-sibling",
    input: { title: "T", anyOf: [{ type: "string", minLength: 2 }] },
    expected: { type: "string", title: "T" },
  },
  {
    name: "anyof-single-nonobject-branch",
    input: { anyOf: [5] },
    expected: { anyOf: [5] },
  },
  {
    name: "tagged-merge",
    input: {
      oneOf: [
        {
          type: "object",
          properties: { kind: { const: "a" }, shared: { type: "string" }, onlyA: { type: "string" } },
          required: ["kind", "shared"],
          additionalProperties: false,
        },
        {
          type: "object",
          properties: { kind: { const: "b" }, shared: { type: "number" }, onlyB: { type: "boolean" } },
          required: ["kind"],
          additionalProperties: false,
        },
      ],
    },
    expected: {
      type: "object",
      properties: {
        kind: { type: "string", enum: ["a", "b"] },
        shared: { anyOf: [{ type: "string" }, { type: "number" }] },
        onlyA: { type: "string" },
        onlyB: { type: "boolean" },
      },
      required: ["kind"],
      additionalProperties: false,
    },
  },
  {
    name: "tagged-merge-with-sibling-keys",
    input: {
      title: "T",
      oneOf: [
        {
          type: "object",
          properties: { kind: { const: "a" }, x: { type: "string" } },
          required: ["kind", "x"],
          additionalProperties: false,
        },
        {
          type: "object",
          properties: { kind: { const: "b" }, y: { type: "number" } },
          required: ["kind"],
          additionalProperties: false,
        },
      ],
    },
    expected: {
      type: "object",
      properties: {
        kind: { type: "string", enum: ["a", "b"] },
        x: { type: "string" },
        y: { type: "number" },
      },
      required: ["kind"],
      additionalProperties: false,
      title: "T",
    },
  },
  {
    name: "tagged-same-value-no-merge",
    input: {
      oneOf: [
        { type: "object", properties: { k: { const: "a" }, x: { type: "string" } } },
        { type: "object", properties: { k: { const: "a" }, y: { type: "string" } } },
      ],
    },
    expected: {
      oneOf: [
        { type: "object", properties: { k: { const: "a" }, x: { type: "string" } } },
        { type: "object", properties: { k: { const: "a" }, y: { type: "string" } } },
      ],
    },
  },
  {
    name: "non-object-branch-no-merge",
    input: {
      oneOf: [{ type: "object", properties: { k: { const: "a" } } }, { type: "string" }],
    },
    expected: {
      oneOf: [{ type: "object", properties: { k: { const: "a" } } }, { type: "string" }],
    },
  },
  {
    name: "definitions-maps",
    input: {
      $defs: { s: { type: "string", minLength: 1, maxLength: 9 } },
      definitions: { n: { type: "number", minimum: 0 } },
      type: "object",
      properties: { a: { $ref: "#/definitions/n" } },
    },
    expected: {
      $defs: { s: { type: "string" } },
      definitions: { n: { type: "number" } },
      type: "object",
      properties: { a: { $ref: "#/definitions/n" } },
    },
  },
  {
    name: "value-keys-retained-verbatim",
    input: {
      type: "object",
      properties: {
        a: {
          type: "string",
          default: { pattern: "keep", minLength: 3 },
          examples: [{ minimum: 1 }],
          const: { maxLength: 2 },
        },
      },
    },
    expected: {
      type: "object",
      properties: {
        a: {
          type: "string",
          default: { pattern: "keep", minLength: 3 },
          examples: [{ minimum: 1 }],
          const: { maxLength: 2 },
        },
      },
    },
  },
  {
    name: "pattern-properties-map",
    input: { patternProperties: { "^x": { type: "string", pattern: "y" } } },
    expected: { patternProperties: { "^x": { type: "string" } } },
  },
];

for (const entry of directCases) {
  record(`direct:${entry.name}`, same(compact(entry.input), entry.expected), true);
}

const spanish = { type: "object", properties: { año: { type: "string", description: "“sí” 😀", default: "café" } } };
record("direct:spanish", same(compact(spanish), spanish), true);
record(
  "direct:nonascii-default",
  same(compact({ type: "string", default: "café", minLength: 1 }), { type: "string", default: "café" }),
  true,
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
  throw new Error(`${report.failed} advertised schema case(s) differ. See ${join(outDir, "report.json")}`);
}
