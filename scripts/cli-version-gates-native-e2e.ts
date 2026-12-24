import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  antigravityHasUsageCommand,
  antigravityReportsUsage,
  antigravityTakesStateFolders,
  claudeTakesPromptSnapshotFlag,
  codexTakesDynamicSubagentTools,
  codexTakesMcpToolListChanged,
} from "../src/backend/cli";

const outDir = join(import.meta.dir, "..", ".openbot-build", "cli-version-gates-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const versions: string[] = [
  "0.0.0",
  "1.5.2",
  "1.5.3",
  "1.5.16",
  "1.5.22",
  "1.5",
  "2.1.262",
  "2.1.263",
  "2.1.264",
  "0.162.0",
  "0.164.0",
  "abc",
  "",
  "1.5.",
];
const results: CaseResult[] = [];
const gates: readonly (readonly [name: string, takes: (version: string) => boolean, accepted: readonly string[]])[] = [
  [
    "claude-prompt-snapshot",
    claudeTakesPromptSnapshotFlag,
    ["2.1.263", "2.1.264", "abc"],
  ],
  [
    "codex-dynamic-subagent",
    codexTakesDynamicSubagentTools,
    ["1.5.2", "1.5.3", "1.5.16", "1.5.22", "1.5", "2.1.262", "2.1.263", "2.1.264", "0.162.0", "0.164.0", "abc", "", "1.5."],
  ],
  [
    "codex-mcp-tool-list",
    codexTakesMcpToolListChanged,
    ["1.5.2", "1.5.3", "1.5.16", "1.5.22", "1.5", "2.1.262", "2.1.263", "2.1.264", "0.164.0", "abc", "", "1.5."],
  ],
  [
    "antigravity-state-folders",
    antigravityTakesStateFolders,
    ["1.5.3", "1.5.16", "1.5.22", "1.5", "2.1.262", "2.1.263", "2.1.264", "abc"],
  ],
  [
    "antigravity-reports-usage",
    antigravityReportsUsage,
    ["1.5.16", "1.5.22", "1.5", "2.1.262", "2.1.263", "2.1.264", "abc"],
  ],
  [
    "antigravity-usage-command",
    antigravityHasUsageCommand,
    ["1.5.22", "1.5", "2.1.262", "2.1.263", "2.1.264", "abc"],
  ],
];
for (const [name, takes, accepted] of gates) {
  for (const version of versions) {
    results.push({ name: `${name}-${version}`, pass: takes(version) === accepted.includes(version), nativeUsed: true });
  }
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
  throw new Error(`${report.failed} cli version gates case(s) differ. See ${join(outDir, "report.json")}`);
}
