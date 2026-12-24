import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const channelAgentToolsOps = nativeAdapter("agent/channel-agent-tools").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-four-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "channel-result",
  channelAgentToolsOps.channelResultNative(
    {
      id: "ch1",
      name: "team",
      title: "Team",
      instructions: "be nice",
      members: [{ agentId: "a1" }, { agentId: "a2" }],
      leadAgentId: "a1",
      isolated: true,
      icon: "star",
      imageUrl: "https://example.com/i.png",
      archived: false,
    },
    [
      ["a1", "Ada"],
      ["a2", "Ben"],
    ],
  ),
  {
    id: "ch1",
    name: "team",
    title: "Team",
    instructions: "be nice",
    members: [
      { agentId: "a1", name: "Ada" },
      { agentId: "a2", name: "Ben" },
    ],
    leadAgentId: "a1",
    isolated: true,
    icon: "star",
    hasImage: true,
    archived: false,
  },
);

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
  throw new Error(`${report.failed} misc sweep four case(s) differ. See ${join(outDir, "report.json")}`);
}
