import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { clearedInheritedOpenCodeKeyEnv } from "../src/backend/opencode-config";
import { nativeAdapter } from "../src/backend/native-request";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "cleared-opencode-key-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const { shouldClearInheritedOpenCodeKeyNative } = nativeAdapter("cleared-opencode-key").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "cleared-opencode-key-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly apiKey: string | null;
  readonly envKey: string | undefined;
}

const cases: Case[] = [
  { name: "both-present", apiKey: "sk-test", envKey: "inherited" },
  { name: "api-only", apiKey: "sk-test", envKey: undefined },
  { name: "env-only", apiKey: null, envKey: "inherited" },
  { name: "neither", apiKey: null, envKey: undefined },
  { name: "empty-api", apiKey: "", envKey: "inherited" },
  { name: "blank-env", apiKey: "sk-test", envKey: "   " },
];
const results: CaseResult[] = [];
const previousEnv = process.env.OPENCODE_API_KEY;
for (const entry of cases) {
  if (entry.envKey === undefined) delete process.env.OPENCODE_API_KEY;
  else process.env.OPENCODE_API_KEY = entry.envKey;
  const native = shouldClearInheritedOpenCodeKeyNative(Boolean(entry.apiKey), Boolean(entry.envKey?.trim()));
  const wired = clearedInheritedOpenCodeKeyEnv(entry.apiKey);
  const expectedNative = Boolean(entry.apiKey) && Boolean(entry.envKey?.trim());
  const pass =
    matchesRecord(entry.name, wired) &&
    native === expectedNative;
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}
if (previousEnv === undefined) delete process.env.OPENCODE_API_KEY;
else process.env.OPENCODE_API_KEY = previousEnv;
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
  throw new Error(`${report.failed} cleared opencode key case(s) differ. See ${join(outDir, "report.json")}`);
}
