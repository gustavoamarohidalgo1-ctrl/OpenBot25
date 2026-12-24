import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createNativeRequest, nativeAdapter, nativeLibrary } from "../src/backend/native-request";

const { duTotalNative } = nativeAdapter("user-files-bytes").required;

const direct = nativeLibrary("agent/mcp-gateway");

const read = (o: unknown) => {
  const r = direct.select("envelope", o);
  if (!r)
    throw new Error("Native operation is unavailable.");
  return JSON.parse(JSON.stringify(r));
};

const mcpGatewayNativeQ = (op: string, ...args: unknown[]) => read({ op, args });

const { ownApiKeyNoticeNative } = createNativeRequest("openbot_provider_accounts", "utf8_growing").operations("agent/provider-accounts");

const gateway = mcpGatewayNativeQ;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirtyfour-native-e2e");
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
const local = { id: "local", transport: "stdio", name: "echo", command: "echo", args: ["hello"], url: "" };
const remote = { id: "remote", transport: "http", name: "remote", url: "https://example.org/mcp" };
push(results, "keep-local-command", gateway("accountConfigApply", local, [remote], "new"), local);
push(results, "local-save", gateway("savePlan", local, [remote], "new"), {
  url: "",
  previousName: null,
  timing: "after-background-work",
});
push(results, "local-edit", gateway("savePlan", { ...local, name: "renamed" }, [local], "new"), {
  url: "",
  previousName: "echo",
  timing: "now",
});
push(results, "keep-http-account", gateway("savePlan", remote, [remote], "new"), {
  url: remote.url,
  previousName: "remote",
  timing: "now",
});
push(results, "separate-http-account", gateway("savePlan", { ...remote, id: "" }, [remote], "new"), {
  url: "https://example.org/mcp#account-new",
  previousName: null,
  timing: "after-background-work",
});

push(results, "du-total", duTotalNative("4096\ta\n8192\ttotal\n"), 8192);
push(results, "du-total-none", duTotalNative("no total here"), null);
push(results, "du-total-big", duTotalNative("99999999999999999999\ttotal"), null);
push(results, "own-api-key-notice", ownApiKeyNoticeNative("claude-api-key", "claude-api-key"), true);
push(results, "own-api-key-notice-no", ownApiKeyNoticeNative("oauth", "claude-api-key"), false);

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
  throw new Error(`${report.failed} misc sweep thirtyfour case(s) differ. See ${join(outDir, "report.json")}`);
}
