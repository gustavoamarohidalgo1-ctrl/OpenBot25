import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isInheritedProfileValue } from "../src/backend/mcp-redaction";
import { nativeAdapter } from "../src/backend/native-request";
const { isInheritedProfileValueNative } = nativeAdapter("inherited-profile").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "inherited-profile-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly varName: string;
  readonly value: string;
}

const cases: Case[] = [
  { name: "path-match", varName: "PATH", value: "profile-value" },
  { name: "path-lowercase-name", varName: "path", value: "profile-value" },
  { name: "path-mismatch", varName: "PATH", value: "other" },
  { name: "unknown-var", varName: "OPENBOT_TEST_UNKNOWN_VAR", value: "profile-value" },
];
const results: CaseResult[] = [];
const previousPath = process.env.PATH;
process.env.PATH = "profile-value";
process.env.OPENBOT_TEST_UNKNOWN_VAR = "profile-value";
for (const entry of cases) {
  process.env.OPENBOT_INHERITED_PROFILE_DISABLED = "1";
  const expected = isInheritedProfileValue(entry.varName, entry.value);
  delete process.env.OPENBOT_INHERITED_PROFILE_DISABLED;
  const native = isInheritedProfileValueNative(entry.varName, entry.value, process.env[entry.varName] ?? null);
  const wired = isInheritedProfileValue(entry.varName, entry.value);
  process.env.OPENBOT_INHERITED_PROFILE_DISABLED = "1";
  const fallback = isInheritedProfileValue(entry.varName, entry.value);
  delete process.env.OPENBOT_INHERITED_PROFILE_DISABLED;
  const pass = wired === expected && fallback === expected && native === expected;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}
if (previousPath === undefined) delete process.env.PATH;
else process.env.PATH = previousPath;
delete process.env.OPENBOT_TEST_UNKNOWN_VAR;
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
  throw new Error(`${report.failed} inherited profile case(s) differ. See ${join(outDir, "report.json")}`);
}
