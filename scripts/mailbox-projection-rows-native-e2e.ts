import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "mailbox-projection-rows-native-e2e");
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
const generatedAt = "2026-01-02T03:04:05.000Z";

push(
  results,
  "attachment-rows",
  parsed(
    mailboxStoreOps.attachmentRowsNative({
      messages: [
        {
          id: 42,
          createdAt: 1000,
          attachments: [
            { id: "att-1", name: "a.png", path: "/tmp/a.png" },
            { id: "att-2", name: "b.txt", path: "/tmp/b.txt" },
          ],
        },
      ],
      drafts: [{ id: "draft-1", name: "d.md", path: "/tmp/d.md", createdAt: "2026-01-01" }],
      generated: [{ id: "gen-1", name: "g.png", path: "/tmp/g.png" }],
      generatedAt,
    }),
  ),
  [
    [
      "att-1",
      "mailbox-message",
      "42",
      "a.png",
      "/tmp/a.png",
      '{"id":"att-1","name":"a.png","path":"/tmp/a.png"}',
      "1000",
    ],
    [
      "att-2",
      "mailbox-message",
      "42",
      "b.txt",
      "/tmp/b.txt",
      '{"id":"att-2","name":"b.txt","path":"/tmp/b.txt"}',
      "1000",
    ],
    [
      "draft-1",
      "draft",
      "draft-1",
      "d.md",
      "/tmp/d.md",
      '{"id":"draft-1","name":"d.md","path":"/tmp/d.md","createdAt":"2026-01-01"}',
      "2026-01-01",
    ],
    [
      "gen-1",
      "generated",
      "gen-1",
      "g.png",
      "/tmp/g.png",
      '{"id":"gen-1","name":"g.png","path":"/tmp/g.png"}',
      generatedAt,
    ],
  ],
);

const message = {
  id: "m-1",
  sender: { kind: "member", agentId: null },
  text: "hello",
  replyToMessageId: "m-0",
  createdAt: "2026-01-01T00:00:00.000Z",
};
push(results, "message-params", parsed(mailboxStoreOps.messageParamsNative(message, 7)), [
  "m-1",
  "member",
  null,
  "hello",
  "m-0",
  "2026-01-01T00:00:00.000Z",
  JSON.stringify(message),
  7,
]);

const delivery = {
  id: "d-1",
  messageId: "m-1",
  recipientAgentId: "agent-1",
  status: "failed",
  turnId: "turn-3",
  error: "boom",
  createdAt: "2026-01-01T01:00:00.000Z",
};
push(results, "delivery-params", parsed(mailboxStoreOps.deliveryParamsNative(delivery, 9)), [
  "d-1",
  "m-1",
  "agent-1",
  "failed",
  "turn-3",
  "boom",
  "2026-01-01T01:00:00.000Z",
  JSON.stringify(delivery),
  9,
]);

push(
  results,
  "reaction-key-agent",
  parsed(
    mailboxStoreOps.reactionKeyNative({ agentId: "a-1", messageId: "m-1", actor: { kind: "agent", agentId: "a-2" } }),
  ),
  ["a-1", "m-1", "agent", "a-2"],
);
push(
  results,
  "reaction-key-member",
  parsed(
    mailboxStoreOps.reactionKeyNative({ agentId: "a-1", messageId: "m-1", actor: { kind: "member", agentId: "x" } }),
  ),
  ["a-1", "m-1", "member", ""],
);
push(
  results,
  "stored-attachment-ids",
  parsed(
    mailboxStoreOps.storedAttachmentIdsNative({ attachments: [{ id: "x-1" }, { name: "no-id" }, { id: 5 }, "raw"] }),
  ),
  ["x-1"],
);
push(results, "stored-attachment-ids-none", parsed(mailboxStoreOps.storedAttachmentIdsNative(null)), []);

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
  throw new Error(`${report.failed} mailbox projection row case(s) differ. See ${join(outDir, "report.json")}`);
}
