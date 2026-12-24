import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentProviderState, AgentProviderStatus } from "@openbot/contracts/ipc";
import { requireRunnableChange, requireRunnableProvider } from "../src/backend/agent/model-tools";
import { checkAgentParameters } from "../src/backend/agent-data/agent-database-rules";
import { queryOperations } from "../src/backend/database/conversation-message-search";
import { operations as opencodeConfigOps } from "../src/backend/opencode-config-native";
import { nativeAdapter } from "../src/backend/native-request";

const { piSkillReadNoteNative } = nativeAdapter("pi-server-keys").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-thirtyone-native-e2e");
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
  "skill-read-note",
  piSkillReadNoteNative({ guideUri: "GUIDE", serverName: "srv" }),
  " is an MCP resource, not a file, so read cannot open it. Load read_mcp_resource with tool_search, then call it with this uri and the server that lists it. The Computer Use guide GUIDE is on server srv.",
);
push(results, "empty-search-page", queryOperations.emptySearchPageNative(), { results: [], total: 0, nextCursor: null });

push(
  results,
  "opencode-config-env",
  opencodeConfigOps.openCodeConfigEnvNative({ envName: "OPENCODE_CONFIG_CONTENT", configText: '{"a":1}' }),
  { OPENCODE_CONFIG_CONTENT: '{"a":1}' },
);

const refuses = (run: () => unknown): boolean => {
  try {
    run();
    return false;
  } catch {
    return true;
  }
};
const codex = { provider: "codex", model: "gpt-5" } as const;
const other = { provider: "codex", model: "gpt-5.5" } as const;
const status = (state: AgentProviderState): AgentProviderStatus[] => [
  { id: "codex", state, version: "1.0.0", message: null },
];
const requireProvider = (statuses: AgentProviderStatus[]) => requireRunnableProvider({ provider: "codex", id: "gpt-5" }, statuses);

push(results, "require-runnable-provider-throws", refuses(() => requireProvider(status("sign-in-required"))), true);
push(results, "require-runnable-provider-ok", refuses(() => requireProvider(status("available"))), false);
push(results, "require-runnable-change", refuses(() => requireRunnableChange(codex, other, status("sign-in-required"))), true);
push(results, "require-runnable-change-same", refuses(() => requireRunnableChange(codex, codex, status("sign-in-required"))), false);
push(results, "match-placeholders-ok", checkAgentParameters([1, 2], "SELECT ?, ?"), { ok: true, value: [1, 2] });
push(results, "match-placeholders-bad", checkAgentParameters([1, 2, 3], "SELECT ?"), {
  ok: false,
  message: "This statement has 1 ? placeholder, but params has 3 values. Give one value for each ? in order.",
});
push(results, "match-placeholders-null", checkAgentParameters([1, 2, 3, 4, 5, 6, 7, 8, 9], "SELECT :name"), {
  ok: true,
  value: [1, 2, 3, 4, 5, 6, 7, 8, 9],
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
  throw new Error(`${report.failed} misc sweep thirtyone case(s) differ. See ${join(outDir, "report.json")}`);
}
