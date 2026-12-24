import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const messagingToolsOps = nativeInlineAdapter("messaging/messaging-tools","openbot_native_messaging_tools_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "redact-embed-native-e2e");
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
  messagingToolsOps.redactEmbedNative({
    embed: {
      title: "t",
      color: 123,
      author: { name: "Ada", url: "https://a.example.com" },
      fields: [{ name: "f", value: "v", inline: true }],
    },
    redacted: {
      title: "[redacted]",
      authorName: "Ada",
      authorUrl: "https://a.example.com",
      fields: [{ name: "f2", value: "v2" }],
    },
  }),
);
results.push({
  name: "redact-embed",
  pass:
    isDynamicRecord(native) &&
    native.title === "[redacted]" &&
    native.color === 123 &&
    isDynamicRecord(native.author) &&
    Array.isArray(native.fields) &&
    isDynamicRecord(native.fields[0]) &&
    native.fields[0].name === "f2" &&
    native.fields[0].inline === true,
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
  throw new Error(`${report.failed} redact embed case(s) differ. See ${join(outDir, "report.json")}`);
}
