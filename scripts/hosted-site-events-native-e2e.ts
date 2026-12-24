import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isHostedSiteMutationTool } from "../src/backend/agent/hosted-site-events";

const outDir = join(import.meta.dir, "..", ".openbot-build", "hosted-site-events-native-e2e");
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

const toolCases: Array<{ name: string; value: string; expected: boolean }> = [
  { name: "publish", value: "publish_site", expected: true },
  { name: "replace", value: "replace_site", expected: true },
  { name: "delete", value: "delete_site", expected: true },
  { name: "plain-publish", value: "publish", expected: false },
  { name: "empty", value: "", expected: false },
  { name: "spanish-name", value: "publicar_página😀", expected: false },
  { name: "uppercase", value: "PUBLISH_SITE", expected: false },
];

for (const { name, value, expected } of toolCases) {
  record(name, isHostedSiteMutationTool(value) === expected, true);
}

process.env.OPENBOT_HOSTED_SITE_EVENTS_DISABLED = "1";
let disabledError = "";
try {
  isHostedSiteMutationTool("publish_site");
} catch (error) {
  disabledError = String(error);
}
delete process.env.OPENBOT_HOSTED_SITE_EVENTS_DISABLED;
record("disabled:native-required", disabledError === "Error: Native operation is unavailable.", true);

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
  throw new Error(`${report.failed} hosted site event case(s) differ. See ${join(outDir, "report.json")}`);
}
