import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { grokHomeDirectory } from "../src/backend/process-confinement";
import { nativeAdapter } from "../src/backend/native-request";

const outDir = join(import.meta.dir, "..", ".openbot-build", "grok-home-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly grokHome: string | undefined;
  readonly home: string;
}

const cases: Case[] = [
  { name: "no-env", grokHome: undefined, home: "/home/user" },
  { name: "env-trimmed", grokHome: "  /custom/grok  ", home: "/home/user" },
  { name: "env-empty", grokHome: "", home: "/home/user" },
  { name: "env-blank", grokHome: "   ", home: "/home/user" },
  { name: "home-trailing-slash", grokHome: undefined, home: "/home/user/" },
  { name: "home-root", grokHome: undefined, home: "/" },
  { name: "home-empty", grokHome: undefined, home: "" },
  { name: "home-relative", grokHome: undefined, home: "relative/home" },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const env = entry.grokHome === undefined ? {} : { GROK_HOME: entry.grokHome };
  const expected = entry.grokHome?.trim() || join(entry.home, ".grok");
  const native = nativeAdapter("grok-home").api.grokHomeDirectoryNative(entry.grokHome ?? null, entry.home);
  const pass = grokHomeDirectory(env, entry.home) === expected && native === expected;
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
  throw new Error(`${report.failed} grok home case(s) differ. See ${join(outDir, "report.json")}`);
}
