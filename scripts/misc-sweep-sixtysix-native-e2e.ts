import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { createNativeRequest, nativeInlineAdapter } from "../src/backend/native-request";
import { operations as turnLifecycleOps } from "../src/backend/agent/turn-lifecycle-native";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";

const { warmArmGuardNative, warmStopIdleNative } = createNativeRequest("openbot_warm_generations", "utf8_growing").operations("agent/warm-generations");
const providerRuntimeOps = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtysix-native-e2e");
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
  "plan-step-emit",
  turnLifecycleOps.planStepDecisionNative({
    previousCurrent: "a",
    planCurrent: "b",
    previousTotal: 3,
    planTotal: 3,
  }),
  { emitRuntime: true },
);

push(results, "warm-arm-drop", warmArmGuardNative({ isCurrent: true, busy: false }), { drop: true });
push(results, "warm-stop-stale", warmStopIdleNative({ warmPresent: true, busy: true }), { code: "markStale" });
push(
  results,
  "side-dispatch-profile",
  providerRuntimeOps.sideClientDispatchNative({
    hasFactory: false,
    purposeMedia: false,
    driverHasMedia: false,
    driverHasProfile: true,
  }),
  { code: "profile" },
);
push(
  results,
  "structure-reuse",
  mailboxStoreOps.conversationStructureReuseNative({
    keptPresent: true,
    sameMessages: true,
    sameDeliveries: true,
    appendable: true,
  }),
  { reuse: true },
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
  throw new Error(`${report.failed} misc sweep sixtysix case(s) differ. See ${join(outDir, "report.json")}`);
}
