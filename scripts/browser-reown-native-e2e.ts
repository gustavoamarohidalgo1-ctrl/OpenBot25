import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import type { BrowserTabOwner, StoredBrowserTab } from "../src/backend/browser-state";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "both owners null": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: null,
      ownerAgentId: null
    }
  ],
  "exact id thread moved": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "agent-1:main",
      ownerAgentId: "agent-1"
    }
  ],
  "thread match claim": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "agent-2:main",
      ownerAgentId: "agent-2"
    }
  ],
  "legacy agent claim": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "agent-11111111-1111-4111-8111-111111111111:main",
      ownerAgentId: "agent-11111111-1111-4111-8111-111111111111"
    }
  ],
  "legacy thread claim": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "agent-11111111-1111-4111-8111-111111111111:main",
      ownerAgentId: "agent-11111111-1111-4111-8111-111111111111"
    }
  ],
  "id claim beats thread claim": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "agent-2:main",
      ownerAgentId: "agent-2"
    }
  ],
  "no owner unchanged": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "nowhere",
      ownerAgentId: "ghost"
    }
  ],
  "null agent stays null": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "agent-1:main",
      ownerAgentId: null
    }
  ],
  "non generated agent id": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "new-thread",
      ownerAgentId: "agent-123"
    }
  ],
  "batch alignment": [
    {
      id: "t1",
      url: "https://example.test/",
      ownerThreadId: "agent-1:main",
      ownerAgentId: "agent-1"
    },
    {
      id: "t2",
      url: "https://example.test/",
      ownerThreadId: null,
      ownerAgentId: null
    },
    {
      id: "t3",
      url: "https://example.test/",
      ownerThreadId: "agent-11111111-1111-4111-8111-111111111111:main",
      ownerAgentId: "agent-11111111-1111-4111-8111-111111111111"
    }
  ],
  "empty tabs": [],
  "empty agents": [
    {
      id: "tab-1",
      url: "https://example.test/",
      ownerThreadId: "x",
      ownerAgentId: "agent-1"
    }
  ]
};

const UUID = "11111111-1111-4111-8111-111111111111";

const agentA: BrowserTabOwner = { id: "agent-1", threadId: "agent-1:main" };
const agentB: BrowserTabOwner = { id: "agent-2", threadId: "agent-2:main" };
const generated: BrowserTabOwner = { id: `agent-${UUID}`, threadId: `agent-${UUID}:main` };

function tab(overrides: Partial<StoredBrowserTab> = {}): StoredBrowserTab {
  return {
    id: "tab-1",
    url: "https://example.test/",
    ownerThreadId: null,
    ownerAgentId: null,
    ...overrides,
  };
}

interface ReownCase {
  readonly name: string;
  readonly tabs: readonly StoredBrowserTab[];
  readonly agents: readonly BrowserTabOwner[];
}

const reownCases: readonly ReownCase[] = [
  { name: "both owners null", tabs: [tab()], agents: [agentA] },
  {
    name: "exact id thread moved",
    tabs: [tab({ ownerAgentId: "agent-1", ownerThreadId: "old-thread" })],
    agents: [agentA],
  },
  {
    name: "thread match claim",
    tabs: [tab({ ownerAgentId: "ghost", ownerThreadId: "agent-2:main" })],
    agents: [agentA, agentB],
  },
  {
    name: "legacy agent claim",
    tabs: [tab({ ownerAgentId: `bot-${UUID}`, ownerThreadId: "somewhere" })],
    agents: [generated],
  },
  {
    name: "legacy thread claim",
    tabs: [tab({ ownerAgentId: "ghost", ownerThreadId: `bot-${UUID}:main` })],
    agents: [generated],
  },
  {
    name: "id claim beats thread claim",
    tabs: [tab({ ownerAgentId: "agent-2", ownerThreadId: "agent-1:main" })],
    agents: [agentA, agentB],
  },
  { name: "no owner unchanged", tabs: [tab({ ownerAgentId: "ghost", ownerThreadId: "nowhere" })], agents: [agentA] },
  {
    name: "null agent stays null",
    tabs: [tab({ ownerAgentId: null, ownerThreadId: "agent-1:main" })],
    agents: [{ id: "agent-9", threadId: "agent-1:main" }],
  },
  {
    name: "non generated agent id",
    tabs: [tab({ ownerAgentId: "agent-123", ownerThreadId: "old" })],
    agents: [{ id: "agent-123", threadId: "new-thread" }],
  },
  {
    name: "batch alignment",
    tabs: [
      tab({ id: "t1", ownerAgentId: "agent-1", ownerThreadId: "old" }),
      tab({ id: "t2" }),
      tab({ id: "t3", ownerAgentId: `bot-${UUID}`, ownerThreadId: `bot-${UUID}:main` }),
    ],
    agents: [agentA, generated],
  },
  { name: "empty tabs", tabs: [], agents: [agentA] },
  { name: "empty agents", tabs: [tab({ ownerAgentId: "agent-1", ownerThreadId: "x" })], agents: [] },
];

const cases = reownCases.map(({ name, tabs, agents }) => ({
  name,
  run: () => snapshotReply("snapshotReownedTabs", "reownStoredTabs", { items: tabs, agents }),
}));

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-reown-native-e2e");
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
  throw new Error(`${report.failed} browser-reown-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
