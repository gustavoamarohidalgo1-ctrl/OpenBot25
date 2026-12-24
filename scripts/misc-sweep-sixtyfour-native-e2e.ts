import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { nativeInlineAdapter } from "../src/backend/native-request";

const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtyfour-native-e2e");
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
  "pending-returns",
  mailboxStoreOps.pendingReturnsNative({
    linkedIds: ["d1", "d2"],
    linked: [
      { id: "d1", agentId: "a1", lane: "main", status: "queued", firstQueuedId: "d9", laneActive: false },
      { id: "d2", agentId: "a1", lane: "main", status: "running", firstQueuedId: null, laneActive: false },
    ],
  }),
  {
    requests: [{ agentId: "a1", lane: "main", started: true, behindOtherWork: false }],
  },
);
push(
  results,
  "saved-generation-bump",
  mailboxStoreOps.savedGenerationNative({
    hasUnsaved: false,
    sourcePresent: true,
    sameMessages: false,
    sameDeliveries: true,
    sameIdempotency: true,
  }),
  { code: "bump" },
);
push(
  results,
  "attachment-paths",
  mailboxStoreOps.attachmentPathsNative({
    attachmentIds: ["f1", "f2"],
    stagedEntries: [{ id: "f1", path: "/tmp/s1" }],
    drafts: [{ id: "f2", path: "/tmp/d2", deleted: false }],
    messages: [],
    generated: [],
  }),
  {
    entries: [
      { id: "f1", path: "/tmp/s1" },
      { id: "f2", path: "/tmp/d2" },
    ],
  },
);
push(
  results,
  "hidden-bounds",
  browserHostOps.hiddenBoundsDecisionNative({
    hasBounds: true,
    isMainWindow: true,
    validatedWidth: 800,
    validatedHeight: 600,
    minWidth: 100,
    minHeight: 100,
  }),
  { code: "bounds", width: 800, height: 600 },
);
push(
  results,
  "has-attention",
  attentionRegistryOps.hasAttentionNative({
    prompts: [],
    approvals: [{ threadMatch: true, turnMatch: true }],
    takeovers: [],
  }),
  { has: true },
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
  throw new Error(`${report.failed} misc sweep sixtyfour case(s) differ. See ${join(outDir, "report.json")}`);
}
