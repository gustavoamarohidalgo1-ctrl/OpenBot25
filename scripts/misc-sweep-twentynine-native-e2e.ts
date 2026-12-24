import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as crmStoreOps } from "../src/backend/crm/crm-store-native";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";
import { operations as opencodeConfigOps } from "../src/backend/opencode-config-native";

const channelStoreOps = nativeInlineAdapter("channel-store", "openbot_native_channel_store_v1").api;

const routineToolsOps = nativeAdapter("agent/routine-tools").api;
const runtimeSnapshot = nativeInlineAdapter("agent/runtime-snapshot", "openbot_native_runtime_snapshot_v1");

const runtimeSnapshotBytesNative = (snapshot: unknown) =>
  runtimeSnapshot.select("number", { op: "runtimeSnapshotBytes", type: "runtime-snapshot", snapshot });

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-twentynine-native-e2e");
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

push(results, "deleted-message", channelStoreOps.isDeletedChannelMessageNative(true, true), true);
push(results, "deleted-message-no", channelStoreOps.isDeletedChannelMessageNative(true, false), false);
push(results, "known-error-key", crmStoreOps.knownErrorKeyNative("error.crm.badCursor"), true);
push(results, "known-error-key-no", crmStoreOps.knownErrorKeyNative("error.crm.nope"), false);
push(
  results,
  "custom-providers-on",
  opencodeConfigOps.customProvidersOnNative({
    harness: "opencode",
    providers: [
      { id: "a", harness: null },
      { id: "b", harness: "other" },
      { id: "c", harness: "opencode" },
    ],
  }),
  [
    { id: "a", harness: null },
    { id: "c", harness: "opencode" },
  ],
);
push(results, "local-timezone", routineToolsOps.localTimezoneNative("Europe/Berlin"), "Europe/Berlin");
push(results, "local-timezone-empty", routineToolsOps.localTimezoneNative(""), "UTC");
push(results, "snapshot-bytes", runtimeSnapshotBytesNative({ a: 1 }), 46);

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
  throw new Error(`${report.failed} misc sweep twentynine case(s) differ. See ${join(outDir, "report.json")}`);
}
