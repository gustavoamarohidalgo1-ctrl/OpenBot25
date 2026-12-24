import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { generatedImageName, generatedVideoName } from "../src/backend/agent/image-generation";

const outDir = join(import.meta.dir, "..", ".openbot-build", "generated-media-names-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases = [
  { name: "image-jpeg", run: () => generatedImageName("/tmp/Photo.JPEG"), expected: "generated-image.jpeg" },
  { name: "image-fallback-png", run: () => generatedImageName("/tmp/noext"), expected: "generated-image.png" },
  { name: "video-words", run: () => generatedVideoName("/tmp/clip.mov", "My Happy Dog Runs Fast Today Now"), expected: "my-happy-dog-runs-fast-today.mov" },
  { name: "video-empty-prompt", run: () => generatedVideoName("/tmp/clip.webm", ""), expected: "generated-video.webm" },
];

const results: CaseResult[] = [];
for (const { name, run, expected } of cases) results.push({ name, pass: matches(run(), expected) });

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} generated-media-names-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
