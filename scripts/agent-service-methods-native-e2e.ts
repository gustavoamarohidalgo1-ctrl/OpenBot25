import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
const agentServiceOps = nativeInlineAdapter("agent-service", "openbot_native_agent_service_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-service-methods-native-e2e");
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

const layout = {
  sections: [
    { id: "sec-1", name: "Projects" },
    { id: "sec-9", name: "Integrations" },
  ],
  agentAssignments: { me: "sec-1", a1: "sec-1", a2: "sec-1", a3: "sec-9" },
  agentOrder: ["a2", "a1", "me"],
};
push(
  results,
  "section-teammates",
  agentServiceOps.sectionTeammatesNative({
    layout,
    agentId: "me",
    skipSectionName: "Integrations",
    agents: [
      { id: "a1", name: "Ada", title: "Eng" },
      { id: "a2", name: "Ben", title: "Design" },
      { id: "a3", name: "Cid", title: "Ops" },
      { id: "me", name: "Me", title: "Lead" },
    ],
    maxTeammates: 10,
  }),
  {
    name: "Projects",
    members: [
      { id: "a2", name: "Ben", title: "Design" },
      { id: "a1", name: "Ada", title: "Eng" },
    ],
  },
);
push(
  results,
  "section-teammates-skipped",
  agentServiceOps.sectionTeammatesNative({
    layout,
    agentId: "a3",
    skipSectionName: "Integrations",
    agents: [{ id: "a1", name: "Ada", title: "Eng" }],
    maxTeammates: 10,
  }),
  null,
);
push(results, "sidebar-chat-ids", agentServiceOps.sidebarChatIdsNative(["ch1", "a1"], ["a1", "a2"]), [
  "ch1",
  "a1",
  "a2",
]);
push(
  results,
  "read-task-page-zero",
  agentServiceOps.readTaskPageNative({
    agentId: "agent-1",
    threadId: "thread-1",
    limitZero: true,
    countHasOlder: true,
    hasCursor: false,
    page: null,
  }),
  {
    conversation: { agentId: "agent-1", threadId: "thread-1", activeTurnId: null, revision: 0, messages: [] },
    hasOlder: true,
  },
);
push(
  results,
  "read-task-page",
  agentServiceOps.readTaskPageNative({
    agentId: "agent-1",
    threadId: "thread-1",
    limitZero: false,
    countHasOlder: false,
    hasCursor: true,
    page: { activeTurnId: "turn-1", revision: 3, messages: [{ id: "m1" }], pageInfo: { hasOlder: true } },
  }),
  {
    conversation: {
      agentId: "agent-1",
      threadId: "thread-1",
      activeTurnId: "turn-1",
      revision: 3,
      messages: [{ id: "m1" }],
    },
    hasOlder: true,
  },
);
push(
  results,
  "read-task-around",
  agentServiceOps.readTaskAroundNative({
    agentId: "agent-1",
    threadId: "thread-1",
    page: { activeTurnId: null, revision: 1, messages: [{ id: "m9" }], pageInfo: { hasOlder: false } },
    hasNewer: true,
  }),
  {
    conversation: {
      agentId: "agent-1",
      threadId: "thread-1",
      activeTurnId: null,
      revision: 1,
      messages: [{ id: "m9" }],
    },
    hasOlder: false,
    hasNewer: true,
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
  throw new Error(`${report.failed} agent service method case(s) differ. See ${join(outDir, "report.json")}`);
}
