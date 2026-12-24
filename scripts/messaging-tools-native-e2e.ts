import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isMessagingOutboundCall, parseMessagingOutboundTool } from "../src/backend/messaging/messaging-tools";
import type { ContextEntry, InboundFile } from "../src/backend/messaging/messaging-types";
import { nativeDocument, nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const messagingTools = nativeInlineAdapter("messaging/messaging-tools", "openbot_native_messaging_tools_v1");

interface HistoryMessage {
  readonly id: string;
  readonly author: string;
  readonly sentAt: string;
  readonly text: string;
  readonly files?: readonly { readonly name: string; readonly path?: string }[];
  readonly direction?: string;
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "messaging-tools-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function inboundFile(name: string, path?: string): InboundFile {
  return {
    id: `id-${name}`,
    name,
    mimeType: "text/plain",
    size: 1,
    url: "file:///tmp/file",
    ...(path === undefined ? {} : { path }),
  };
}

function entry(id: string, text: string, over: Partial<ContextEntry> = {}): ContextEntry {
  return { id, authorName: "Ada", text, sentAt: "2026-01-01T00:00:00.000Z", ...over };
}

function expected(id: string, text: string, extra: Pick<HistoryMessage, "files" | "direction"> = {}) {
  return { id, author: "Ada", sentAt: "2026-01-01T00:00:00.000Z", text, ...extra };
}

function boundedHistory(messages: readonly ContextEntry[]): readonly HistoryMessage[] {
  const response = bridgeValue({
    op: "backendMediumLogic.messagingHistoryResult",
    h: { place: "chan", platform: "slack", note: null, messages: messages.map((message) => ({ ...message })) },
    s: "channel",
  });
  const text = Object(response).contentItems[0].text;
  return nativeDocument<{ messages: HistoryMessage[] }>("object", text)?.messages ?? [];
}

function same(messages: readonly ContextEntry[], expectedValue: unknown): boolean {
  return JSON.stringify(boundedHistory(messages)) === JSON.stringify(expectedValue);
}

record("empty:native", same([], []), true);
record("plain:order", same([entry("1", "one"), entry("2", "two")], [expected("1", "one"), expected("2", "two")]), true);
record("truncate:over-limit", same([entry("1", "x".repeat(2_500))], [expected("1", `${"x".repeat(2_000)}…`)]), true);
record("truncate:at-limit-kept", same([entry("1", "y".repeat(2_000))], [expected("1", "y".repeat(2_000))]), true);
record(
  "files:mapped-with-and-without-path",
  same(
    [entry("1", "one", { files: [inboundFile("a.txt", "/tmp/a.txt"), inboundFile("b.txt")] })],
    [expected("1", "one", { files: [{ name: "a.txt", path: "/tmp/a.txt" }, { name: "b.txt" }] })],
  ),
  true,
);
record(
  "files:empty-omitted-and-empty-path-omitted",
  same(
    [entry("1", "one", { files: [] }), entry("2", "two", { files: [inboundFile("a.txt", "")] })],
    [expected("1", "one"), expected("2", "two", { files: [{ name: "a.txt" }] })],
  ),
  true,
);
record(
  "direction:included",
  same([entry("1", "one", { direction: "outgoing" })], [expected("1", "one", { direction: "outgoing" })]),
  true,
);

{
  const many = Array.from({ length: 13 }, (_unused, index) => entry(String(index + 1), "x".repeat(2_500)));
  const native = boundedHistory(many);
  record(
    "budget:break-excludes-crossing-and-stops",
    JSON.stringify(native.map((message) => message.id)) ===
      JSON.stringify(["3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13"]),
    true,
  );
}

{
  const newest = entry("n", "z".repeat(2_000));
  const olderAtLimit = entry("o", "z".repeat(2_000), { files: [inboundFile("f".repeat(19_977))] });
  const atLimit = boundedHistory([olderAtLimit, newest]);
  record(
    "budget:exact-limit-included",
    JSON.stringify(atLimit.map((message) => message.id)) === '["o","n"]',
    true,
  );
  const olderOverLimit = entry("o", "z".repeat(2_000), { files: [inboundFile("f".repeat(19_978))] });
  const overLimit = boundedHistory([olderOverLimit, newest]);
  record("budget:one-over-excluded", JSON.stringify(overLimit.map((message) => message.id)) === '["n"]', true);
}

record(
  "wired:plain",
  JSON.stringify(boundedHistory([entry("1", "one")])) === JSON.stringify([expected("1", "one")]),
  true,
);
record(
  "wired:truncation-length",
  (boundedHistory([entry("1", "x".repeat(2_500))])[0]?.text.length ?? 0) === 2_001,
  true,
);

record("nonascii:wired-text-kept", boundedHistory([entry("1", "café")])[0]?.text === "café", false);
record(
  "nonascii:author",
  JSON.stringify(boundedHistory([entry("1", "one", { authorName: "café" })])) ===
    JSON.stringify([{ ...expected("1", "one"), author: "café" }]),
  true,
);

record(
  "outbound-filter-invalid",
  messagingTools.required.isOutboundCallNative({
    tool: "messaging_post",
    inSet: true,
    hasConnection: false,
    hasPlace: false,
  }) === true &&
    messagingTools.required.isOutboundCallNative({
      tool: "messaging_history",
      inSet: false,
      hasConnection: true,
      hasPlace: false,
    }) === true &&
    messagingTools.required.isOutboundCallNative({
      tool: "messaging_history",
      inSet: false,
      hasConnection: false,
      hasPlace: false,
    }) === false &&
    JSON.stringify(
      messagingTools.decode("messagingHistoryFilter", {
        op: "historyFilter",
        query: "cats",
        beforeIso: "2026-01-01T00:00:00.000Z",
      }),
    ) === '{"query":"cats","before":"2026-01-01T00:00:00.000Z"}' &&
    messagingTools.required.invalidToolErrorNative({
      issues: [
        { code: "unrecognized_keys", keys: ["foo", "bar"], path: [], message: "unused" },
        { code: "invalid_type", keys: [], path: ["limit"], message: "Expected number" },
      ],
      unknownKeys: "unknown argument.",
    }) === "Remove foo, bar: unknown argument. limit: Expected number Correct the arguments and retry.",
  true,
);

record(
  "wired:outbound-call",
  isMessagingOutboundCall("messaging_post", {}) &&
    isMessagingOutboundCall("messaging_history", { connection: "c1" }) &&
    !isMessagingOutboundCall("messaging_history", {}),
  true,
);
record(
  "wired:history-filter",
  JSON.stringify(
    parseMessagingOutboundTool("messaging_history", {
      connection: "c1",
      place: "p1",
      query: "cats",
      before: "2026-01-01T00:00:00Z",
    }),
  ).includes('"filter":{"query":"cats","before":"2026-01-01T00:00:00.000Z"}'),
  true,
);

const failed = results.filter((entryResult) => !entryResult.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entryResult) => entryResult.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} messaging tools case(s) differ. See ${join(outDir, "report.json")}`);
}
