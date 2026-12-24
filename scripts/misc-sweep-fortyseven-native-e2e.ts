import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const acpAgentCheckOps = nativeInlineAdapter("acp-agent-check", "openbot_native_acp_agent_check_v1").required;
const liveVoiceClassifyOps = nativeAdapter("agent/live-voice-classify").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fortyseven-native-e2e");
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
  "live-request-proceed",
  liveVoiceClassifyOps.liveRequestNative({
    methodOk: true,
    threadMatches: true,
    namespaceMatches: true,
    toolMatches: true,
    textPresent: true,
  }),
  "proceed",
);
push(
  results,
  "live-request-error",
  liveVoiceClassifyOps.liveRequestNative({
    methodOk: true,
    threadMatches: false,
    namespaceMatches: true,
    toolMatches: true,
    textPresent: true,
  }),
  "respondError",
);
push(
  results,
  "live-request-empty",
  liveVoiceClassifyOps.liveRequestNative({
    methodOk: true,
    threadMatches: true,
    namespaceMatches: true,
    toolMatches: true,
    textPresent: false,
  }),
  "emptyText",
);
push(
  results,
  "sync-view-hide",
  browserHostOps.syncAttachedViewNative({
    visible: true,
    hasBounds: true,
    hasTab: true,
    tabClosing: true,
    tabDestroyed: false,
    secretSubmitted: false,
    takeoverHas: false,
    hasTargetWindow: true,
    targetDestroyed: false,
    attachedDiffers: false,
  }),
  "hide",
);
push(
  results,
  "sync-view-mount-new",
  browserHostOps.syncAttachedViewNative({
    visible: true,
    hasBounds: true,
    hasTab: true,
    tabClosing: false,
    tabDestroyed: false,
    secretSubmitted: false,
    takeoverHas: false,
    hasTargetWindow: true,
    targetDestroyed: false,
    attachedDiffers: true,
  }),
  "mountNew",
);
push(
  results,
  "elicitation-accept",
  acpAgentCheckOps.elicitationOutcomeNative({ action: "accept", content: { key: "value" } }),
  {
    outcome: "accept",
    content: { key: "value" },
  },
);
push(results, "elicitation-cancel", acpAgentCheckOps.elicitationOutcomeNative({ action: "timeout", content: null }), {
  outcome: "cancel",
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
  throw new Error(`${report.failed} misc sweep fortyseven case(s) differ. See ${join(outDir, "report.json")}`);
}
