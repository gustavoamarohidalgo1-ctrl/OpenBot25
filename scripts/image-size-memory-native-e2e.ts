import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ImageSize } from "@openbot/contracts/image-size";
import { ImageSizeMemory } from "../src/backend/image-header-size";
import { nativeAdapter } from "../src/backend/native-request";
const { imageSizeRememberNative } = nativeAdapter("image-size-memory").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "image-size-memory-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly keys: string[];
  readonly id: string;
  readonly limit: number;
}

const cases: Case[] = [
  { name: "append", keys: ["a", "b"], id: "c", limit: 4096 },
  { name: "refresh-existing", keys: ["a", "b", "c"], id: "a", limit: 4096 },
  { name: "evict-oldest", keys: ["a", "b", "c"], id: "d", limit: 3 },
  { name: "limit-one", keys: ["a"], id: "b", limit: 1 },
  { name: "limit-zero", keys: ["a"], id: "b", limit: 0 },
  { name: "empty-keys", keys: [], id: "x", limit: 4096 },
];

function mirror(keys: readonly string[], id: string, limit: number): string[] {
  const result = keys.filter((key) => key !== id);
  result.push(id);
  while (result.length > limit) result.shift();
  return result;
}
const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = mirror(entry.keys, entry.id, entry.limit);
  const native = imageSizeRememberNative(entry.keys, entry.id, entry.limit);
  const pass = JSON.stringify(native) === JSON.stringify(expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

const memory = new ImageSizeMemory();
const size: ImageSize = { width: 1, height: 1 };
for (let index = 0; index < 4097; index += 1) memory.remember(`id-${index}`, size);
const evicted = memory.get("id-0") === undefined;
const kept = memory.get("id-4096") !== undefined;
results.push({ name: "class-evicts-first", pass: evicted && kept, nativeUsed: true });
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
  throw new Error(`${report.failed} image size memory case(s) differ. See ${join(outDir, "report.json")}`);
}
