import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const providerRuntimeOps = nativeInlineAdapter("agent/provider-runtime", "openbot_native_provider_runtime_v1", "OPENBOT_PROVIDER_RUNTIME_DISABLED").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fiftythree-native-e2e");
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
  "status-off",
  providerRuntimeOps.statusRowNative({
    off: true,
    providerId: "codex",
    providerState: "available",
    accountType: null,
    sourcePresent: true,
    sourceIsSystem: true,
    resolvedIncomplete: true,
    passedOverPresent: true,
    passedOverSource: "bundled",
    sourceForCompare: "system",
    lastErrorPresent: true,
    antigravityKey: false,
    codexApiKey: true,
    museKey: false,
    modelSourcePresent: false,
  }),
  {
    off: true,
    unverified: false,
    cliIncomplete: false,
    includeOtherCliVersion: false,
    includeLastError: false,
    apiKeyInUse: false,
  },
);
push(
  results,
  "status-muse-unverified",
  providerRuntimeOps.statusRowNative({
    off: false,
    providerId: "muse",
    providerState: "available",
    accountType: "muse-unverified",
    sourcePresent: false,
    sourceIsSystem: false,
    resolvedIncomplete: false,
    passedOverPresent: false,
    passedOverSource: null,
    sourceForCompare: null,
    lastErrorPresent: false,
    antigravityKey: false,
    codexApiKey: false,
    museKey: true,
    modelSourcePresent: false,
  }),
  {
    off: false,
    unverified: true,
    cliIncomplete: false,
    includeOtherCliVersion: false,
    includeLastError: false,
    apiKeyInUse: true,
  },
);
push(
  results,
  "status-codex-flags",
  providerRuntimeOps.statusRowNative({
    off: false,
    providerId: "codex",
    providerState: "available",
    accountType: "apiKey",
    sourcePresent: true,
    sourceIsSystem: true,
    resolvedIncomplete: true,
    passedOverPresent: true,
    passedOverSource: "bundled",
    sourceForCompare: "system",
    lastErrorPresent: true,
    antigravityKey: false,
    codexApiKey: true,
    museKey: false,
    modelSourcePresent: true,
  }),
  {
    off: false,
    unverified: false,
    cliIncomplete: true,
    includeOtherCliVersion: true,
    includeLastError: true,
    apiKeyInUse: true,
  },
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
  throw new Error(`${report.failed} misc sweep fiftythree case(s) differ. See ${join(outDir, "report.json")}`);
}
