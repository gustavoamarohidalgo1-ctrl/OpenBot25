import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const subagentUpdatesOps = nativeInlineAdapter("agent/subagent-updates", "openbot_native_subagent_updates_v1").required;
const outDir = join(import.meta.dir, "..", ".openbot-build", "subagent-codex-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check(
  "codex-spawn",
  parseNative(
    subagentUpdatesOps.foldCodexSubagentItemNative(
      [],
      { tool: "spawnAgent", receiverThreadIds: ["c1"], prompt: "Review the diff", model: "gpt-5" },
      "2026-01-01T00:00:00Z",
      40,
    ),
  ),
  [
    {
      id: "c1",
      title: "Review the diff",
      agentType: "gpt-5",
      prompt: "Review the diff",
      status: "running",
      startedAt: "2026-01-01T00:00:00Z",
      endedAt: null,
      steps: [],
      error: null,
    },
  ],
);
check(
  "codex-child-step",
  parseNative(
    subagentUpdatesOps.foldCodexChildItemNative(
      [
        {
          id: "c1",
          title: "T",
          agentType: null,
          prompt: null,
          status: "running",
          startedAt: "t0",
          endedAt: null,
          steps: [],
          error: null,
        },
      ],
      "c1",
      { id: "s1", type: "commandExecution", command: "ls -la" },
      40,
    ),
  ),
  [
    {
      id: "c1",
      title: "T",
      agentType: null,
      prompt: null,
      status: "running",
      startedAt: "t0",
      endedAt: null,
      steps: [{ id: "s1", kind: "command", text: "ls -la" }],
      error: null,
    },
  ],
);
check(
  "codex-end-child",
  parseNative(
    subagentUpdatesOps.endCodexChildNative(
      [
        {
          id: "c1",
          title: "T",
          agentType: null,
          prompt: null,
          status: "running",
          startedAt: "t0",
          endedAt: null,
          steps: [],
          error: null,
        },
      ],
      "c1",
      "failed",
      "t1",
    ),
  ),
  [
    {
      id: "c1",
      title: "T",
      agentType: null,
      prompt: null,
      status: "failed",
      startedAt: "t0",
      endedAt: "t1",
      steps: [],
      error: null,
    },
  ],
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
  throw new Error(`${report.failed} subagent codex case(s) differ. See ${join(outDir, "report.json")}`);
}
