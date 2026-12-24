import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";

const { isStoppedWriteNative, ownKeyLinkTargetNative } = nativeAdapter("agent-api-keys").required;
const { refuseCookieNative } = nativeInlineAdapter("browser-consent", "openbot_native_browser_consent_v1").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-fortyeight-native-e2e");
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
  "own-key-link-target",
  ownKeyLinkTargetNative({ vaultFolder: ".vault", agentId: "agent-1", name: "openai.key", separator: "/" }),
  "../.vault/agent-1/openai.key",
);
push(
  results,
  "stopped-write",
  isStoppedWriteNative({
    name: "openai.key.123e4567-e89b-12d3-a456-426614174000.tmp",
    writtenKeysFile: "written-keys.json",
    apiKeyNameMatches: true,
  }),
  true,
);
push(
  results,
  "stopped-write-other",
  isStoppedWriteNative({
    name: "random-name.tmp",
    writtenKeysFile: "written-keys.json",
    apiKeyNameMatches: false,
  }),
  false,
);
push(results, "refuse-cookie-https", refuseCookieNative("https://example.com"), true);
push(results, "refuse-cookie-file", refuseCookieNative("file:///tmp/x.html"), false);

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
  throw new Error(`${report.failed} misc sweep fortyeight case(s) differ. See ${join(outDir, "report.json")}`);
}
