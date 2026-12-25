import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { clearFlatBackground } from "../src/backend/workflows/flat-background";

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fiftysix-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

const flatPixels = new Uint8Array(4 * 4 * 4);
for (let index = 0; index < flatPixels.length; index += 4) flatPixels.set([10, 20, 30, 255], index);
const cleared = Uint8Array.from(flatPixels);
push(results, "flat-clear", [clearFlatBackground(cleared, 4, 4), [...cleared]], [true, [...new Uint8Array(64)]]);
const kept = Uint8Array.from(flatPixels);
push(results, "flat-too-small", [clearFlatBackground(kept, 2, 4), [...kept]], [false, [...flatPixels]]);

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
  throw new Error(`${report.failed} misc sweep fiftysix case(s) differ. See ${join(outDir, "report.json")}`);
}
