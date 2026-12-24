import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { nativeAdapter } from "../src/backend/native-request";

const outDir = join(import.meta.dir, "..", ".openbot-build", "history-unknown-reference-native-e2e");
mkdirSync(outDir, { recursive: true });

const { unknownReferenceMessageNative } = nativeAdapter("agent/history-unknown-reference").required;

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  {
    name: "before",
    actual: unknownReferenceMessageNative("before"),
    expected:
      "Use nextCursor or a messageId from an earlier answer of this chat. For another chat, send its taskId again.",
  },
  {
    name: "message-id",
    actual: unknownReferenceMessageNative("messageId"),
    expected:
      "This chat has no such message. Use a messageId from an earlier answer of this chat, or the Message ID of a teammate request. For another chat, send its taskId again.",
  },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} unknown reference case(s) differ. See ${join(outDir, "report.json")}`);
