import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "empty-lasting": "lasting",
  "empty-turn-expired": "turn",
  "empty-not-managed": null,
  "empty-wrong-model": null,
  "empty-ok-status": null,
  "start-refused": "refused",
  "start-changed": "changed",
  "start-none": "none",
  "start-unmanaged": "none",
  "managed-model": true,
  "managed-other": false,
  "managed-null": false,
  "status-unauthorized": true,
  "status-ok": false,
  "turn-outcome": true,
  "lasting-outcome": false,
  "is-lasting-yes": true,
  "is-lasting-no": false
};

const kimiSignInCheckOps = nativeAdapter("kimi-sign-in-check").api;

const cases = [
  { name: "empty-lasting", run: () => kimiSignInCheckOps.refusedAfterEmptyNative({ model: "kimi-code/k2", managed: true, status: 401, expiresAt: null, nowMs: 1000 }) },
  { name: "empty-turn-expired", run: () => kimiSignInCheckOps.refusedAfterEmptyNative({ model: "kimi-code/k2", managed: true, status: 401, expiresAt: 1, nowMs: 2000 }) },
  { name: "empty-not-managed", run: () => kimiSignInCheckOps.refusedAfterEmptyNative({ model: "kimi-code/k2", managed: false, status: 401, expiresAt: null, nowMs: 1000 }) },
  { name: "empty-wrong-model", run: () => kimiSignInCheckOps.refusedAfterEmptyNative({ model: "other/k2", managed: true, status: 401, expiresAt: null, nowMs: 1000 }) },
  { name: "empty-ok-status", run: () => kimiSignInCheckOps.refusedAfterEmptyNative({ model: "kimi-code/k2", managed: true, status: 200, expiresAt: null, nowMs: 1000 }) },
  { name: "start-refused", run: () => kimiSignInCheckOps.refusedAtStartNative(true, "h1", "h1") },
  { name: "start-changed", run: () => kimiSignInCheckOps.refusedAtStartNative(true, "h1", "h2") },
  { name: "start-none", run: () => kimiSignInCheckOps.refusedAtStartNative(true, null, "h1") },
  { name: "start-unmanaged", run: () => kimiSignInCheckOps.refusedAtStartNative(false, "h1", "h1") },
  { name: "managed-model", run: () => kimiSignInCheckOps.isManagedModelNative("kimi-code/k2") },
  { name: "managed-other", run: () => kimiSignInCheckOps.isManagedModelNative("other/k2") },
  { name: "managed-null", run: () => kimiSignInCheckOps.isManagedModelNative(null) },
  { name: "status-unauthorized", run: () => kimiSignInCheckOps.signInRequiredStatusNative(401) },
  { name: "status-ok", run: () => kimiSignInCheckOps.signInRequiredStatusNative(200) },
  { name: "turn-outcome", run: () => kimiSignInCheckOps.isTurnOutcomeNative("turn") },
  { name: "lasting-outcome", run: () => kimiSignInCheckOps.isTurnOutcomeNative("lasting") },
  { name: "is-lasting-yes", run: () => kimiSignInCheckOps.isLastingOutcomeNative("lasting") },
  { name: "is-lasting-no", run: () => kimiSignInCheckOps.isLastingOutcomeNative("turn") },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "kimi-sign-in-check-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} kimi-sign-in-check-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
