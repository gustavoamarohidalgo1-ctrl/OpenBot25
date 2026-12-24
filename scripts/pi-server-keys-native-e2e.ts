import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ClaudeMcpServer } from "../src/backend/mcp-provider-shapes";
import { piMcpServerKeys } from "../src/backend/pi-mcp";
import { piMcpServerName } from "../src/backend/pi-mcp-names";
import { nativeAdapter } from "../src/backend/native-request";

const { piMcpServerKeysNative } = nativeAdapter("pi-server-keys").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "pi-server-keys-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const nameSets: string[][] = [[], ["github"], ["github", "slack"], ["café", "🚀server"], ["a b", "c:d"]];
const results: CaseResult[] = [];
for (const names of nameSets) {
  const servers: Record<string, ClaudeMcpServer> = JSON.parse(
    JSON.stringify(Object.fromEntries(names.map((name) => [name, {}]))),
  );
  process.env.OPENBOT_PI_SERVER_KEYS_DISABLED = "1";
  const expected = [...piMcpServerKeys(servers).entries()];
  delete process.env.OPENBOT_PI_SERVER_KEYS_DISABLED;
  const native = piMcpServerKeysNative(names);
  const wired = [...piMcpServerKeys(servers).entries()];
  process.env.OPENBOT_PI_SERVER_KEYS_DISABLED = "1";
  const fallback = [...piMcpServerKeys(servers).entries()];
  delete process.env.OPENBOT_PI_SERVER_KEYS_DISABLED;
  const mirror = names.map((name) => [piMcpServerName("external", name), name]);
  const pass =
    JSON.stringify(wired) === JSON.stringify(expected) &&
    JSON.stringify(fallback) === JSON.stringify(expected) &&
    JSON.stringify(native) === JSON.stringify(mirror.map((entry) => entry[0]));
  results.push({ name: names.join(",") || "empty", pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} pi server keys case(s) differ. See ${join(outDir, "report.json")}`);
}
