import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { COMPUTER_USE_MCP_SERVER_NAME } from "@openbot/contracts/ipc";
import { piMcpServerName } from "../src/backend/pi-mcp-names";

const outDir = join(import.meta.dir, "..", ".openbot-build", "pi-mcp-names-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly kind: "external" | "local";
  readonly serverName: string;
  readonly expected: string;
}

const cases: Case[] = [
  {
    name: "external-computer-use",
    kind: "external",
    serverName: COMPUTER_USE_MCP_SERVER_NAME,
    expected: "openbot_5b90cc48",
  },
  {
    name: "local-computer-use",
    kind: "local",
    serverName: COMPUTER_USE_MCP_SERVER_NAME,
    expected: "openbot_c5eb3c43",
  },
  { name: "external-github", kind: "external", serverName: "github", expected: "openbot_00497e28" },
  { name: "local-github", kind: "local", serverName: "github", expected: "openbot_db09f644" },
  { name: "external-empty", kind: "external", serverName: "", expected: "openbot_2827a166" },
  { name: "local-empty", kind: "local", serverName: "", expected: "openbot_f971795d" },
  { name: "dotted-name", kind: "local", serverName: "my.server-1", expected: "openbot_70a9ac99" },
  { name: "colon-name", kind: "external", serverName: "a:b:c", expected: "openbot_3c8ed68a" },
  { name: "unicode-name", kind: "external", serverName: "café-日本", expected: "openbot_2bc0c19d" },
  { name: "emoji-name", kind: "local", serverName: "🚀server", expected: "openbot_9307ec6b" },
  { name: "spaces-newline", kind: "external", serverName: "a b\nc", expected: "openbot_ee99d4ef" },
  { name: "quotes-backslash", kind: "local", serverName: 'a"b\\c', expected: "openbot_0cdd36fd" },
  { name: "long-name", kind: "external", serverName: "x".repeat(5000), expected: "openbot_1f7dcacd" },
];

const results: CaseResult[] = [];
for (const { name, kind, serverName, expected } of cases) {
  results.push({ name, pass: piMcpServerName(kind, serverName) === expected, nativeUsed: true });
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
  throw new Error(`${report.failed} pi mcp names case(s) differ. See ${join(outDir, "report.json")}`);
}
