import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isWebProtocol } from "../src/backend/password-vault";
import { nativeAdapter } from "../src/backend/native-request";

const { isWebProtocolNative } = nativeAdapter("web-protocol").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "web-protocol-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly url: string;
}

const cases: Case[] = [
  { name: "https", url: "https://example.com/page" },
  { name: "http", url: "http://example.com" },
  { name: "ftp", url: "ftp://example.com/file" },
  { name: "file", url: "file:///tmp/x" },
  { name: "data", url: "data:text/plain,hi" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const url = new URL(entry.url);
  const expected = isWebProtocol(url);
  const native = isWebProtocolNative(url.protocol);
  const wired = isWebProtocol(url);
  const pass = wired === expected && native === expected;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} web protocol case(s) differ. See ${join(outDir, "report.json")}`);
}
