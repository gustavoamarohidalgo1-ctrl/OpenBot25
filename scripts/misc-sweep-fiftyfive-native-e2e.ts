import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";

import { operations as browserHostOps } from "../src/backend/browser-host-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fiftyfive-native-e2e");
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
  "tool-tabs-assemble",
  browserHostOps.toolTabsAssembleNative({
    candidates: [
      { tab: { id: "a", chat: "this" }, canUse: true },
      { tab: { id: "b", chat: "other" }, canUse: true },
      { tab: { id: "c", chat: "this" }, canUse: false },
    ],
    currentActiveTabId: "c",
    otherChatTabs: 3,
    thisChat: "this",
    noChat: "none",
    otherChatTabsNote: "OTHER",
  }),
  {
    tabs: [
      { id: "a", chat: "this" },
      { id: "b", chat: "other" },
    ],
    activeTabId: "b",
    otherChatTabs: 3,
    includeOtherNote: true,
  },
);

push(
  results,
  "delta-agent-message",
  turnLifecycleOps.handleDeltaNative({
    method: "item/agentMessage/delta",
    deltaNonBlank: true,
    itemTypeCommentary: false,
    messageTextEmpty: false,
  }),
  { markAgent: true, markAny: true, traceKind: "message", skipEmptySummaryPart: false },
);
push(
  results,
  "delta-summary-part",
  turnLifecycleOps.handleDeltaNative({
    method: "item/reasoning/summaryPartAdded",
    deltaNonBlank: true,
    itemTypeCommentary: false,
    messageTextEmpty: true,
  }),
  { markAgent: false, markAny: true, traceKind: "reasoning", skipEmptySummaryPart: true },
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
  throw new Error(`${report.failed} misc sweep fiftyfive case(s) differ. See ${join(outDir, "report.json")}`);
}
