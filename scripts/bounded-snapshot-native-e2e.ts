import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("agent/conversation-runtime");
function boundedSnapshotNative(fields: NativeRecord<"BoundedSnapshotInput">): string | undefined {
  return callNative.select("text", {
    op: "boundedSnapshot",
    snapshot: fields.snapshot,
    retainedAll: fields.retainedAll,
    boundedMessages: [...fields.boundedMessages],
    bytes: fields.bytes,
    signature: fields.signature,
    textSize: fields.textSize,
    messageSignatures: fields.messageSignatures.map(([id, signature]) => [id, signature]),
    omittedIds: [...fields.omittedIds],
    outsideWindowIds: [...fields.outsideWindowIds],
  });
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "bounded-snapshot-native-e2e");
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
  "bounded-snapshot",
  parseNative(
    boundedSnapshotNative({
      snapshot: {
        agentId: "agent-1",
        threadId: "t1",
        activeTurnId: null,
        revision: 3,
        messages: [
          { id: "m1", text: "hi" },
          { id: "m2", text: "yo" },
        ],
      },
      retainedAll: false,
      boundedMessages: [{ id: "m2", text: "yo" }],
      bytes: 42,
      signature: "sig",
      textSize: 7,
      messageSignatures: [["m2", "hash2"]],
      omittedIds: ["m1"],
      outsideWindowIds: [],
    }),
  ),
  {
    snapshot: {
      agentId: "agent-1",
      threadId: "t1",
      activeTurnId: null,
      revision: 3,
      messages: [{ id: "m2", text: "yo" }],
    },
    bytes: 42,
    signature: "sig",
    textSize: 7,
    messageSignatures: [["m2", "hash2"]],
    omittedIds: ["m1"],
    outsideWindowIds: [],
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
  throw new Error(`${report.failed} bounded snapshot case(s) differ. See ${join(outDir, "report.json")}`);
}
