import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationSubagent } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import {
  endCodexChild,
  foldCodexChildItem,
  foldCodexSubagentActivity,
  foldCodexSubagentItem,
} from "../src/backend/agent/subagent-updates";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "start-subagent": [
    {
      id: "sub-1",
      title: "Research",
      agentType: null,
      prompt: "Research",
      status: "running",
      startedAt: "2026-01-01T00:01:00.000Z",
      endedAt: null,
      steps: [],
      error: null
    }
  ],
  "drop-subagent": [
    {
      id: "sub-1",
      title: "Research",
      agentType: "explore",
      prompt: null,
      status: "completed",
      startedAt: "2026-01-01T00:00:00.000Z",
      endedAt: "2026-01-01T00:01:00.000Z",
      steps: [],
      error: null
    }
  ],
  "codex-agent-name": [
    {
      id: "sub-2",
      title: "team",
      agentType: null,
      prompt: null,
      status: "running",
      startedAt: "2026-01-01T00:01:00.000Z",
      endedAt: null,
      steps: [],
      error: null
    }
  ],
  "codex-agent-name-bad": [
    {
      id: "sub-2",
      title: "sub-2",
      agentType: null,
      prompt: null,
      status: "running",
      startedAt: "2026-01-01T00:01:00.000Z",
      endedAt: null,
      steps: [],
      error: null
    }
  ],
  "codex-status": [
    {
      id: "sub-1",
      title: "Research",
      agentType: "explore",
      prompt: null,
      status: "failed",
      startedAt: "2026-01-01T00:00:00.000Z",
      endedAt: "2026-01-01T00:01:00.000Z",
      steps: [],
      error: "boom"
    }
  ],
  "codex-child-step": [
    {
      id: "sub-1",
      title: "Research",
      agentType: "explore",
      prompt: null,
      status: "running",
      startedAt: "2026-01-01T00:00:00.000Z",
      endedAt: null,
      steps: [
        {
          id: "step-1",
          kind: "command",
          text: "ls -la"
        }
      ],
      error: null
    }
  ],
  "codex-child-step-reasoning": [
    {
      id: "sub-1",
      title: "Research",
      agentType: "explore",
      prompt: null,
      status: "running",
      startedAt: "2026-01-01T00:00:00.000Z",
      endedAt: null,
      steps: [
        {
          id: "step-2",
          kind: "thinking",
          text: "one\ntwo"
        }
      ],
      error: null
    }
  ]
};

const NOW = "2026-01-01T00:01:00.000Z";
const subagent: ConversationSubagent = {
  id: "sub-1",
  title: "Research",
  agentType: "explore",
  prompt: null,
  status: "running",
  startedAt: "2026-01-01T00:00:00.000Z",
  endedAt: null,
  steps: [],
  error: null,
};
const activity = (agentPath: unknown): DynamicRecord => ({
  type: "subAgentActivity",
  kind: "started",
  agentThreadId: "sub-2",
  agentPath,
});

const cases = [
  {
    name: "start-subagent",
    run: () => foldCodexSubagentItem([], { tool: "spawnAgent", receiverThreadIds: ["sub-1"], prompt: "Research" }, NOW),
  },
  { name: "drop-subagent", run: () => endCodexChild([subagent], "sub-1", "completed", NOW) },
  { name: "codex-agent-name", run: () => foldCodexSubagentActivity([], activity("/root/agent/team/"), NOW) },
  { name: "codex-agent-name-bad", run: () => foldCodexSubagentActivity([], activity(42), NOW) },
  {
    name: "codex-status",
    run: () =>
      foldCodexSubagentItem(
        [subagent],
        { tool: "wait", receiverThreadIds: ["sub-1"], agentsStates: { "sub-1": { status: "errored", message: "boom" } } },
        NOW,
      ),
  },
  {
    name: "codex-child-step",
    run: () => foldCodexChildItem([subagent], "sub-1", { id: "step-1", type: "commandExecution", command: "ls -la" }),
  },
  {
    name: "codex-child-step-reasoning",
    run: () =>
      foldCodexChildItem([subagent], "sub-1", {
        id: "step-2",
        type: "reasoning",
        summary: ["one", "two"],
        content: ["ignored"],
      }),
  },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "subagent-state-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} subagent-state-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
