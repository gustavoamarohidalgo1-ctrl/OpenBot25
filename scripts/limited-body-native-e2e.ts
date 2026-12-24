import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { readLimitedBody } from "../src/backend/limited-body";
import { nativeAdapter } from "../src/backend/native-request";
const { declaredTooLargeNative } = nativeAdapter("limited-body").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "limited-body-native-e2e");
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

interface DeclaredCase {
  readonly name: string;
  readonly text: string | null;
  readonly limit: number;
}

const cases: DeclaredCase[] = [
  { name: "missing-header", text: null, limit: 100 },
  { name: "empty-header", text: "", limit: 100 },
  { name: "blank-header", text: "   ", limit: 100 },
  { name: "exact-limit", text: "100", limit: 100 },
  { name: "over-limit", text: "101", limit: 100 },
  { name: "padded-over", text: " 101 ", limit: 100 },
  { name: "plus-sign", text: "+101", limit: 100 },
  { name: "negative", text: "-101", limit: 100 },
  { name: "fraction-over", text: "100.5", limit: 100 },
  { name: "exponent-equal", text: "1e2", limit: 100 },
  { name: "exponent-over", text: "1.01e2", limit: 100 },
  { name: "hex-over", text: "0x65", limit: 100 },
  { name: "hex-equal", text: "0x64", limit: 100 },
  { name: "binary-over", text: "0b1100101", limit: 100 },
  { name: "octal-over", text: "0o145", limit: 100 },
  { name: "signed-hex-nan", text: "-0x65", limit: 100 },
  { name: "infinity", text: "Infinity", limit: 100 },
  { name: "negative-infinity", text: "-Infinity", limit: 100 },
  { name: "huge-exponent", text: "1e999", limit: 100 },
  { name: "invalid-text", text: "abc", limit: 100 },
  { name: "trailing-junk", text: "12a", limit: 100 },
  { name: "leading-dot", text: ".5", limit: 100 },
  { name: "trailing-dot", text: "101.", limit: 100 },
  { name: "double-sign", text: "--5", limit: 100 },
  { name: "bare-hex-prefix", text: "0x", limit: 100 },
  { name: "nonascii", text: "café", limit: 100 },
];

for (const entry of cases) {
  const oracle = entry.text === null ? false : Number.isFinite(Number(entry.text)) && Number(entry.text) > entry.limit;
  const native = declaredTooLargeNative(entry.text, entry.limit);
  record(entry.name, native === oracle, native !== undefined);
}

const probe = new Response("hi", { headers: { "content-length": "999" } });
if (probe.headers.get("content-length") === "999") {
  const runWired = async (): Promise<string> => {
    const failing = (reason: "too-large" | "unreadable"): Error => new Error(reason);
    try {
      const body = await Effect.runPromise(
        readLimitedBody(new Response("hi", { headers: { "content-length": "999" } }), 100, failing),
      );
      return `ok:${body.toString()}`;
    } catch (error) {
      return `fail:${error instanceof Error ? error.message : "unknown"}`;
    }
  };
  const wired = await runWired();
  record("wired:declared-too-large", wired === "fail:too-large", true);
} else {
  record("wired:declared-too-large", true, false);
}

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
  throw new Error(`${report.failed} limited body case(s) differ. See ${join(outDir, "report.json")}`);
}
