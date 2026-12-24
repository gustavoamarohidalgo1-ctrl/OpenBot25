import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const consentScriptNative = nativeInlineAdapter("browser-consent","openbot_native_browser_consent_v1",).api.consentScriptNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fortyfive-native-e2e");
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

const consent = consentScriptNative({
  selectorsJson: '["#reject"]',
  rejectLabelJson: '"reject all"',
  cookieTextJson: '"cookie"',
  consentNameJson: '"consent"',
  watchMs: 15000,
});
push(
  results,
  "consent-script",
  !!consent &&
    consent.startsWith("(() => {") &&
    consent.includes('const selectors = ["#reject"];') &&
    consent.includes("setTimeout(stop, 15000);") &&
    consent.trimEnd().endsWith("})();"),
  true,
);

push(results, "set-removing-add", bridgeValue({ op: "providerCliLogic.setRemoving", hasKey: false, removing: true }), "add");

push(results, "set-removing-noop", bridgeValue({ op: "providerCliLogic.setRemoving", hasKey: true, removing: true }), "noop");

push(results, "pool-decision", bridgeValue({ op: "providerCliLogic.poolDecision", support: true, pools: true, storePool: { leftOut: ["x"] } }), {
  leftOut: ["x"],
});

push(results, "pool-decision-none", bridgeValue({ op: "providerCliLogic.poolDecision", support: false, pools: true, storePool: null }), null);

push(
  results,
  "live-voice-account",
  bridgeValue({ op: "providerCliLogic.liveVoiceAccount", supportCodex: true, accountId: "acc-1", isDefault: false, storedExists: true }),
  "acc-1",
);

push(
  results,
  "live-voice-account-none",
  bridgeValue({ op: "providerCliLogic.liveVoiceAccount", supportCodex: true, accountId: "acc-1", isDefault: false, storedExists: false }),
  null,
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
  throw new Error(`${report.failed} misc sweep fortyfive case(s) differ. See ${join(outDir, "report.json")}`);
}
