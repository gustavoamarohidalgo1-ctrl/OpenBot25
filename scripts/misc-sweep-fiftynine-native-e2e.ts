import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as browserHostOps } from "../src/backend/browser-host-native";

import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { nativeInlineAdapter } from "../src/backend/native-request";
const dashboardRefresherOps = nativeInlineAdapter("dashboard-refresher", "openbot_native_dashboard_refresher_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fiftynine-native-e2e");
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
  "retain-ok",
  mailboxStoreOps.retainEditDecisionNative({
    deliveryStatus: "queued",
    deliveryEditId: "e1",
    editId: "e1",
    draftCount: 2,
    maxAttachments: 10,
    uniqueCount: 2,
  }),
  { code: "ok" },
);
push(
  results,
  "retain-count-invalid",
  mailboxStoreOps.retainEditDecisionNative({
    deliveryStatus: "queued",
    deliveryEditId: "e1",
    editId: "e1",
    draftCount: 3,
    maxAttachments: 10,
    uniqueCount: 2,
  }),
  { code: "countInvalid" },
);
push(
  results,
  "queue-grouping",
  mailboxStoreOps.queueGroupingNative({
    targets: ["a1"],
    combined: [
      [
        "a1",
        [
          { messageId: "m1", status: "welcome" },
          { messageId: "m2", status: "queued" },
          { messageId: "m3", status: "queued" },
        ],
      ],
    ],
    executionMessageIds: ["m2"],
    messages: [{ id: "m1", welcome: true }, { id: "m2" }, { id: "m3" }],
    welcomePendingStatuses: ["welcome"],
  }),
  { welcomes: ["a1"], openIndices: [{ agentId: "a1", indices: [0, 2] }] },
);
push(
  results,
  "dashboard-sync-actions",
  dashboardRefresherOps.dashboardSyncActionsNative({
    cards: [
      { id: "c1", hasRefresh: true, command: "a", everySeconds: 30 },
      { id: "c2", hasRefresh: true, command: "b", everySeconds: 60 },
      { id: "c3", hasRefresh: false, command: null, everySeconds: null },
    ],
    slots: [{ cardId: "c1", command: "a", everySeconds: 30 }],
  }),
  { actions: ["presentSkip", "presentSet", "absent"] },
);

push(
  results,
  "scripted-release-plan",
  browserHostOps.scriptedReleaseNative({
    hasScripted: true,
    hasExposed: true,
    scriptedOrigins: ["https://a.example", "https://b.example"],
    exposedOrigins: ["https://b.example", "https://c.example"],
    taintedOrigins: ["https://b.example"],
    otherTabs: [
      { isSelf: true, frameOrigins: ["https://a.example"], connected: true },
      { isSelf: false, frameOrigins: ["https://a.example"], connected: false },
    ],
  }),
  {
    earlyReturn: false,
    purgeOrigins: ["https://b.example"],
    remarks: [{ tabIndex: 1, origin: "https://a.example", kind: "worker" }],
  },
);
push(
  results,
  "proxy-failure-sign-in",
  browserHostOps.proxyFailureNative({
    proxyErrorFound: true,
    proxyPresent: true,
    proxyKind: "http",
    computerSystem: false,
    exitAddress: false,
    reasonSignIn: true,
  }),
  { code: "signIn" },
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
  throw new Error(`${report.failed} misc sweep fiftynine case(s) differ. See ${join(outDir, "report.json")}`);
}
