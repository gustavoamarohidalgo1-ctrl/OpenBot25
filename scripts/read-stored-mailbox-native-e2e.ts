import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "read-stored-mailbox-native-e2e");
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
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const complete = parseNative(
  mailboxStoreOps.readStoredMailboxNative({
    value: {
      version: 2,
      messages: [{ id: "m1" }],
      deliveries: [{ id: "d1", messageId: "m1" }],
      drafts: [],
      pausedAgentIds: ["a1"],
      idempotency: { k1: "m1" },
      reactions: [],
    },
    messagesReadable: [true],
    deliveriesReadable: [true],
    draftsReadable: [],
    generatedReadable: [],
    pausedReadable: [true],
    idempotencyEntries: [["k1", "m1"]],
    idempotencyReadable: [true],
    reactionsReadable: [],
  }),
);
const completeState = isDynamicRecord(complete) && isDynamicRecord(complete.state) ? complete.state : undefined;
check(
  "complete",
  completeState?.version === 3 &&
    Array.isArray(completeState?.messages) &&
    completeState.messages.length === 1 &&
    isDynamicRecord(complete) &&
    Array.isArray(complete.skippedRows) &&
    complete.skippedRows.length === 0,
  complete,
);
const skipped = parseNative(
  mailboxStoreOps.readStoredMailboxNative({
    value: {
      version: 3,
      messages: [{ id: "m1" }, { foo: 1 }],
      deliveries: [
        { id: "d1", messageId: "m1" },
        { id: "d2", messageId: "mx" },
      ],
      drafts: [],
      pausedAgentIds: [],
      idempotency: {},
      reactions: [],
    },
    messagesReadable: [true, false],
    deliveriesReadable: [true, false],
    draftsReadable: [],
    generatedReadable: [],
    pausedReadable: [],
    idempotencyEntries: [],
    idempotencyReadable: [],
    reactionsReadable: [],
  }),
);
const skippedState = isDynamicRecord(skipped) && isDynamicRecord(skipped.state) ? skipped.state : undefined;
const skippedRows = isDynamicRecord(skipped) && Array.isArray(skipped.skippedRows) ? skipped.skippedRows : undefined;
const firstSkipped = isDynamicRecord(skippedRows?.[0]) ? skippedRows[0] : undefined;
const secondSkipped = isDynamicRecord(skippedRows?.[1]) ? skippedRows[1] : undefined;
check(
  "skipped",
  Array.isArray(skippedState?.deliveries) &&
    skippedState.deliveries.length === 1 &&
    skippedRows?.length === 2 &&
    firstSkipped?.kind === "message" &&
    firstSkipped?.id === null &&
    secondSkipped?.kind === "delivery" &&
    secondSkipped?.id === "d2",
  skipped,
);
const corrupt = parseNative(
  mailboxStoreOps.readStoredMailboxNative({
    value: {
      version: 9,
      messages: [],
      deliveries: [],
      drafts: [],
      pausedAgentIds: [],
      idempotency: {},
      reactions: [],
    },
    messagesReadable: [],
    deliveriesReadable: [],
    draftsReadable: [],
    generatedReadable: [],
    pausedReadable: [],
    idempotencyEntries: [],
    idempotencyReadable: [],
    reactionsReadable: [],
  }),
);
check("corrupt-undefined", corrupt === undefined, corrupt);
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
  throw new Error(`${report.failed} read stored mailbox case(s) differ. See ${join(outDir, "report.json")}`);
}
