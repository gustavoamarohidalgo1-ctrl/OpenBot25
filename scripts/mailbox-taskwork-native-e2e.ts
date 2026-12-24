import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "mailbox-taskwork-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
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
  "task-work-groups",
  parsed(
    mailboxStoreOps.taskWorkGroupsNative([
      {
        id: "d1",
        status: "running",
        waitsPlan: false,
        taskId: "task-a",
        messageTaskId: "task-a",
        messageText: "run",
        messageCreatedAt: "2026-01-01",
        queueOrder: 2,
        createdAt: "2026-01-01",
      },
      {
        id: "d2",
        status: "queued",
        waitsPlan: false,
        taskId: null,
        messageTaskId: "task-b",
        messageText: "second",
        messageCreatedAt: "2026-01-02",
        queueOrder: 5,
        createdAt: "2026-01-02",
      },
      {
        id: "d3",
        status: "queued",
        waitsPlan: false,
        taskId: null,
        messageTaskId: "task-b",
        messageText: "first",
        messageCreatedAt: "2026-01-01",
        queueOrder: 5,
        createdAt: "2026-01-01",
      },
      {
        id: "d4",
        status: "queued",
        waitsPlan: true,
        taskId: null,
        messageTaskId: "task-a",
        messageText: "held",
        messageCreatedAt: "2026-01-03",
        queueOrder: 1,
        createdAt: "2026-01-03",
      },
    ]),
  ),
  [
    { taskId: "task-a", active: true, queuedMessages: [], queue: [] },
    {
      taskId: "task-b",
      active: false,
      queuedMessages: [
        { deliveryId: "d3", text: "first", createdAt: "2026-01-01" },
        { deliveryId: "d2", text: "second", createdAt: "2026-01-02" },
      ],
      queue: [
        ["d3", 1],
        ["d2", 2],
      ],
    },
  ],
);

push(
  results,
  "runtime-work-select",
  parsed(
    mailboxStoreOps.runtimeWorkSelectNative({
      candidates: [
        {
          id: "d1",
          messageId: "m1",
          agentId: "a1",
          turnId: "t1",
          status: "running",
          isCurrentFailure: false,
          listedPresent: true,
          welcome: false,
          messagePresent: true,
          messageText: "hello world",
          error: null,
        },
        {
          id: "d2",
          messageId: "m2",
          agentId: "a1",
          turnId: null,
          status: "running",
          isCurrentFailure: false,
          listedPresent: true,
          welcome: false,
          messagePresent: true,
          messageText: "duplicate agent",
          error: null,
        },
        {
          id: "d3",
          messageId: "m3",
          agentId: "a2",
          turnId: null,
          status: "failed",
          isCurrentFailure: true,
          listedPresent: true,
          welcome: false,
          messagePresent: true,
          messageText: "failed one",
          error: "boom",
        },
        {
          id: "d4",
          messageId: "m4",
          agentId: "a3",
          turnId: null,
          status: "running",
          isCurrentFailure: false,
          listedPresent: false,
          welcome: false,
          messagePresent: true,
          messageText: "unlisted",
          error: null,
        },
      ],
      attentionLimit: 5,
      workingLimit: 5,
      textLimit: 5,
    }),
  ),
  [
    { id: "d3", agentId: "a2", turnId: null, status: "failed", text: "faile", error: "boom" },
    { id: "d1", agentId: "a1", turnId: "t1", status: "running", text: "hello", error: null },
  ],
);
push(
  results,
  "runtime-work-missing",
  mailboxStoreOps.runtimeWorkSelectNative({
    candidates: [
      {
        id: "d9",
        messageId: "m9",
        agentId: "a9",
        turnId: null,
        status: "running",
        isCurrentFailure: false,
        listedPresent: true,
        welcome: false,
        messagePresent: false,
        messageText: "",
        error: null,
      },
    ],
    attentionLimit: 5,
    workingLimit: 5,
    textLimit: 10,
  }),
  "error:Mailbox message is missing: m9",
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
  throw new Error(`${report.failed} mailbox taskwork case(s) differ. See ${join(outDir, "report.json")}`);
}
