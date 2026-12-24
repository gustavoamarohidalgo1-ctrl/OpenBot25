import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as crmStoreOps } from "../src/backend/crm/crm-store-native";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";
import { operations as opencodeConfigOps } from "../src/backend/opencode-config-native";

const channelRepliesOps = nativeInlineAdapter("channel-replies", "openbot_native_channel_replies_v1").required;

const kimiUsageOps = nativeAdapter("kimi-usage").api;
const { itemDataNative } = nativeAdapter("workflows/github-item-data").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-twelve-native-e2e");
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

push(
  results,
  "native-provider-entries",
  opencodeConfigOps.nativeProviderEntriesNative([
    { id: "mistral-1", usable: true, entry: { name: "Mistral" } },
    { id: "other", usable: false, entry: { name: "Other" } },
  ]),
  { "mistral-1": { name: "Mistral" } },
);
push(
  results,
  "native-provider-entries-none",
  opencodeConfigOps.nativeProviderEntriesNative([{ id: "x", usable: false, entry: {} }]),
  null,
);

const cursor = Buffer.from(JSON.stringify(["key-1", 42]), "utf8").toString("base64url");
push(results, "cursor-key", crmStoreOps.cursorKeyNative(cursor), ["key-1", 42]);
push(results, "cursor-key-bad", crmStoreOps.cursorKeyNative("!!!"), "error:error.crm.badCursor");

push(
  results,
  "request-reply-count",
  channelRepliesOps.requestReplyCountNative(
    [
      { id: "r1", parentTaskId: null, requestMessageId: "m1", rootTaskId: "r1", sourceMessageIds: ["m1"] },
      { id: "c1", parentTaskId: "r1", requestMessageId: "m2", rootTaskId: "r1", sourceMessageIds: ["channel-reply-9"] },
      { id: "c2", parentTaskId: "r1", requestMessageId: "m3", rootTaskId: "r1", sourceMessageIds: ["regular"] },
    ],
    "m1",
    "channel-reply-",
  ),
  1,
);

push(
  results,
  "item-data",
  itemDataNative({
    number: 7,
    pullRequest: true,
    title: "Fix it",
    body: "details",
    url: "https://example.com/7",
    author: "octocat",
    state: "open",
    labels: ["bug"],
  }),
  {
    number: 7,
    pullRequest: true,
    title: "Fix it",
    body: "details",
    url: "https://example.com/7",
    author: "octocat",
    state: "open",
    labels: ["bug"],
  },
);

push(
  results,
  "rolling-window",
  kimiUsageOps.rollingWindowNative([
    { mins: 10080, reading: { usedPercent: 10 } },
    { mins: 300, reading: { usedPercent: 90 } },
    { mins: 60, reading: null },
  ]),
  { usedPercent: 90 },
);

const lateTexts = { f: "FAILED", n: "NOT_SAVED", si: "SHOWN_IMG", sv: "SHOWN_VID", ft: "saved __FILE__" };
push(
  results,
  "late-text-file",
  bridgeValue({
    op: "agentToolsLogic.creditLateText",
    s: true,
    k: "image",
    t: JSON.stringify({ file: "/tmp/out.png" }),
    x: lateTexts,
  }),
  "SHOWN_IMG saved /tmp/out.png",
);
push(
  results,
  "late-text-failed",
  bridgeValue({ op: "agentToolsLogic.creditLateText", s: false, k: "video", t: null, x: lateTexts }),
  "FAILED",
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
  throw new Error(`${report.failed} misc sweep twelve case(s) differ. See ${join(outDir, "report.json")}`);
}
