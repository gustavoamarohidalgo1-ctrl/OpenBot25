import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { notConnected } from "../src/backend/mcp-oauth-proxy";

const outDir = join(import.meta.dir, "..", ".openbot-build", "not-connected-native-e2e");
mkdirSync(outDir, { recursive: true });

const failure = (fields: { code?: string; syscall?: string }, cause?: unknown) =>
  Object.assign(new Error("request failed", { cause }), fields);
const refused = failure({ code: "EAI_AGAIN" });
const other = failure({ code: "OTHER" });

const cases = [
  { name: "code-timeout", error: failure({ code: "UND_ERR_CONNECT_TIMEOUT" }), expected: true },
  { name: "syscall-connect", error: failure({ syscall: "connect" }), expected: true },
  { name: "cause-chain", error: failure({}, refused), expected: true },
  { name: "cause-third", error: failure({}, failure({}, failure({}, refused))), expected: true },
  { name: "cause-too-deep", error: failure({}, failure({}, failure({}, failure({}, refused)))), expected: false },
  { name: "aggregate-all", error: new AggregateError([refused, failure({ syscall: "connect" })]), expected: true },
  { name: "aggregate-mixed", error: new AggregateError([refused, other]), expected: false },
  { name: "aggregate-empty", error: new AggregateError([]), expected: false },
  { name: "plain-error", error: failure({}, other), expected: false },
  { name: "not-an-error", error: "EAI_AGAIN", expected: false },
];

const results = cases.map(({ name, error, expected }) => ({ name, pass: notConnected(error) === expected }));

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} not-connected-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
