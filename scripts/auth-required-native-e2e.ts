import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeLibrary } from "../src/backend/native-request";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "auth-required": {
    key: "error.provider.opencodeProviderKeyRefused",
    params: {
      provider: "prov"
    },
    text: null,
    log: null
  },
  "auth-endpoint": {
    key: "error.provider.customEndpointKeyMissing",
    params: {
      provider: "Mine"
    },
    text: null,
    log: null
  },
  "auth-none": null
};

const authRequired = (extra: Record<string, unknown>) =>
  nativeLibrary("acp-flavor-opencode").answer("authRequiredPlan", {
    isRequestError: true,
    code: -32000,
    message: "",
    keylessRefusal: false,
    endpoint: null,
    model: "prov/model-1",
    freeModel: false,
    savedKey: false,
    refusalStatus: 401,
    savedKeyShadowed: false,
    provider: "prov",
    providerKeyStored: true,
    ...extra,
  });

const cases = [
  { name: "auth-required", run: () => authRequired({}) },
  { name: "auth-endpoint", run: () => authRequired({ endpoint: { name: "Mine", hasCredentials: false } }) },
  { name: "auth-none", run: () => authRequired({ isRequestError: false }) },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "auth-required-native-e2e");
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
  throw new Error(`${report.failed} auth-required-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
