import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "mailbox-changes-wire-native-e2e");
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
const native = parseNative(
  mailboxStoreOps.mailboxChangesWireNative({
    changes: {
      messageIds: ["m1"],
      deliveryIds: [],
      draftIds: [],
      generatedAttachmentIds: [],
      reactionKeys: [],
      idempotencyUpserts: [["k1", "m1"]],
      idempotencyDeletes: [],
    },
    messageLookup: { m1: { id: "m1" } },
    deliveryLookup: {},
  }),
);
results.push({
  name: "mailbox-wire",
  pass:
    isDynamicRecord(native) &&
    Array.isArray(native.messageIds) &&
    native.messageIds[0] === "m1" &&
    isDynamicRecord(native.messageLookup) &&
    isDynamicRecord(native.messageLookup.m1),
  nativeUsed: native !== undefined,
});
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
  throw new Error(`${report.failed} mailbox changes wire case(s) differ. See ${join(outDir, "report.json")}`);
}
