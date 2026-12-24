import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { Glob } from "bun";
import catalog from "../native/openbot-native/operations.json";
import * as engine from "../src/backend/native-request";

const [part, parts, output] = [Number(process.argv[2]), Number(process.argv[3]), String(process.argv[4])];
let state = 1;
const random = () => {
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)] as T;
const texts = ["", "a", "hello world", "año ñ", "😀 x", "a\\b\"c", "2026-12-22T10:00:00.000Z", "{\"a\":1}", "[]", "null", "true", "/Users/x/file.txt", "https://example.com/a?b=c", " spaced ", "line\nline", "claude", "\u2028"];
const numbers = [0, 1, -1, 2, 10, 1.5, 1e6, 1766400000000, 4096];
const wild = [undefined, null, Number.NaN, "", "x", 0, {}, [], { a: undefined }, { a: Number.POSITIVE_INFINITY }, [undefined], new Date(0), true];
let records: Record<string, unknown> = {};
function make(type: any, depth = 0): unknown {
  if (!type || typeof type !== "object" || depth > 5) return pick(texts);
  if (random() < 0.02) return pick(wild);
  const [kind, inner] = Object.entries<any>(type)[0] ?? [];
  const many = (build: () => unknown) => Array.from({ length: Math.floor(random() * 3) }, build);
  switch (kind) {
    case "text": return pick(texts);
    case "boolean": return random() < 0.5;
    case "number": case "finite": return pick(numbers);
    case "integer": case "nonnegative": return Math.abs(Math.floor(pick(numbers)));
    case "nullableText": return random() < 0.3 ? null : pick(texts);
    case "nullableNumber": return random() < 0.3 ? null : pick(numbers);
    case "nullableBoolean": return random() < 0.3 ? null : random() < 0.5;
    case "strings": case "nullableStrings": return many(() => pick(texts));
    case "numbers": return many(() => pick(numbers));
    case "booleans": return many(() => random() < 0.5);
    case "stringRows": return many(() => many(() => pick(texts)));
    case "optionalText": return random() < 0.4 ? undefined : pick(texts);
    case "record": return { [pick(["a", "id", "text", "type"])]: pick(texts), n: pick(numbers) };
    case "records": return many(() => ({ id: pick(texts), text: pick(texts), n: pick(numbers) }));
    case "input": case "inputs": return pick([pick(texts), pick(numbers), null, { id: pick(texts) }, [pick(texts)]]);
    case "dictionary": return typeof inner === "object" ? { k: make(inner, depth + 1) } : { k: pick(texts) };
    case "nullable": return random() < 0.3 ? null : make(inner, depth + 1);
    case "optional": return random() < 0.3 ? undefined : make(inner, depth + 1);
    case "list": case "readonlyList": return many(() => make(inner, depth + 1));
    case "rows": case "mutableRows": return many(() => fields(inner, depth + 1));
    case "structure": case "mutableStructure": case "shape": case "readonlyShape": case "retain": return fields(inner, depth + 1);
    case "choice": return pick(Object.keys(inner));
    case "union": return make(pick(Object.values(inner)), depth + 1);
    case "tuple": case "readonlyTuple": return Object.values(inner).map((item) => make(item, depth + 1));
    case "named": return make(records[Object.keys(inner)[0] ?? ""], depth + 1);
    case "schema": case "readonly": return make(inner, depth + 1);
    case "true": return true;
    case "false": return false;
    case "null": return null;
    case "constant": return Number(Object.keys(inner)[0]);
    default: return pick(texts);
  }
}
const fields = (spec: any, depth: number) => Object.fromEntries(Object.entries(spec ?? {}).map(([key, type]) => [key, make(type, depth)]));
records = (await import("../native/openbot-native/protocol.json")).default.records as Record<string, unknown>;

const groups = new Map<string, () => any>();
for await (const file of new Glob("**/*.ts").scan("src/backend")) {
  if (file.includes("native-request")) continue;
  const source = await Bun.file(`src/backend/${file}`).text();
  for (const [, group, name] of source.matchAll(/nativeInlineAdapter\s*\(\s*"([^"]+)"\s*,\s*"([^"]+)"/g))
    groups.set(String(group), () => engine.nativeInlineAdapter(group as never, name as never).api);
  for (const [, group] of source.matchAll(/nativeAdapter\s*\(\s*"([^"]+)"/g))
    groups.set(String(group), () => engine.nativeAdapter(group as never).api);
}
const skip = new Set(existsSync(`${output}.skip`) ? readFileSync(`${output}.skip`, "utf8").split("\n") : []);
const done = new Set(existsSync(`${output}.done`) ? readFileSync(`${output}.done`, "utf8").split("\n") : []);
const lines: string[] = [];
let index = 0;
let total = 0;
let answered = 0;
const show = (value: unknown) => {
  if (value !== undefined) answered += 1;
  const text = value === undefined ? "undefined" : JSON.stringify(value);
  return text.length > 400 ? `${text.slice(0, 200)}#${Bun.hash(text)}` : text;
};
const attempt = (run: () => unknown) => { try { return show(run()); } catch (error) { return `throws ${error instanceof Error ? error.name : "x"}`; } };
for (const group of [...groups.keys()].sort()) {
  const specs = (catalog as Record<string, Record<string, any>>)[group];
  if (!specs || index++ % parts !== part) continue;
  if (done.has(group)) continue;
  const api = groups.get(group)?.();
  for (const [name, spec] of Object.entries(specs)) {
    if (skip.has(`${group}.${name}`)) continue;
    writeFileSync(`${output}.now`, `${group}.${name}`);
    for (let round = 0; round < 12; round += 1) {
      state = Number(Bun.hash(`${group}.${name}#${round}`) & 0x7fffffffn);
      const args = spec.args ? Object.values<any>(spec.args).map((arg) => make(arg.type)) : [spec.input ? make(spec.input) : fields(spec.fields, 0)];
      if (round > 8) args[Math.floor(random() * args.length)] = pick(wild);
      const label = `${group}.${name}#${round}`;
      lines.push(`${label} ${attempt(() => api[name](...args))}`);
      if (api[name].document && round % 3 === 0) lines.push(`${label} document ${attempt(() => api[name].document(pick(["json", "array", "object", "emptyAsNull"]), ...args))}`);
      if (spec.slots && api[name].from) {
        const record = args[0] as Record<string, unknown> | null | undefined;
        const values = Object.values<any>(spec.slots).map((slot) => (record as any)?.[Object.keys(slot)[0] ?? ""]);
        lines.push(`${label} from ${attempt(() => api[name].from(...values))}`);
      }
    }
  }
  appendFileSync(output, `${lines.join("\n")}\n`);
  total += lines.length;
  lines.length = 0;
  appendFileSync(`${output}.done`, `${group}\n`);
}
console.log(`groups ${groups.size}, part ${part}: ${total} calls, ${answered} with an answer`);
