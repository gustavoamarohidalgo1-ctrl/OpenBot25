import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { stepLabel } from "../src/backend/agent/step-labels";

const outDir = join(import.meta.dir, "..", ".openbot-build", "step-labels-path-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => unknown, expected: unknown): void {
  let pass = true;
  try {
    assert.deepStrictEqual(run(), expected);
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

const label = (type: "read" | "listFiles", path: string) =>
  stepLabel({ type: "commandExecution", commandActions: [{ type, path }] });
const reading = (name: string) => `Reading the file ${name}…`;
const looking = (path: string) => `Looking through the folder ${path}…`;

check("file-posix", () => label("read", "/work/project/index.ts"), reading("index.ts"));
check("file-quoted", () => label("read", "'/work/project/index.ts'"), reading("index.ts"));
check("file-trailing-slash", () => label("read", "/work/project/"), reading("project"));
check("shown-home", () => label("listFiles", homedir()), looking("~"));
check("shown-inside-home", () => label("listFiles", `${homedir()}/work/file.ts`), looking("~/work/file.ts"));
check("shown-outside", () => label("listFiles", "/etc/hosts"), looking("/etc/hosts"));
check("strip-quotes", () => label("listFiles", "'/work/x'"), looking("/work/x"));
check("strip-no-quotes", () => label("listFiles", "/work/x"), looking("/work/x"));
check("quote-equal", () => label("listFiles", `/${"b".repeat(47)}`), looking(`/${"b".repeat(47)}`));
check("quote-over", () => label("listFiles", `/${"b".repeat(48)}`), looking(`/${"b".repeat(46)}…`));

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) throw new Error(`${report.failed} step-labels-path case(s) differ. See ${join(outDir, "report.json")}`);
