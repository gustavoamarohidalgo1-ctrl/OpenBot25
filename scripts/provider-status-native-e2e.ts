import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentProviderStatus } from "@openbot/contracts/ipc";
import { updateProviderStatus } from "../src/backend/agent/provider-status";

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-status-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: JSON.stringify(actual) === JSON.stringify(expected) });
}

function status(id: AgentProviderIdShim, extra: Partial<AgentProviderStatus> = {}): AgentProviderStatus {
  return { id, state: "available", version: "1.0", message: null, ...extra };
}

type AgentProviderIdShim = AgentProviderStatus["id"];

check(
  "update-undefined",
  updateProviderStatus(undefined, "claude", { state: "sign-in-required", version: null, message: "login" }),
  [{ id: "claude", state: "sign-in-required", version: null, message: "login" }],
);
const input: AgentProviderStatus[] = [
  status("codex", { accounts: undefined }),
  status("claude", { state: "error", version: null, message: "x" }),
];
const updated = updateProviderStatus(input, "codex", { state: "outdated", version: "0.9", message: "old" });
check("update-existing", updated, [
  { id: "codex", state: "outdated", version: "0.9", message: "old" },
  { id: "claude", state: "error", version: null, message: "x" },
]);
const first = updated[0];
if (first) first.message = "mutated";
check("update-does-not-change-the-input", input[0]?.message, null);
for (const message of ["Inicia sesión “ahora”.", "Año 😀 e\u0301\u00a0fin"]) {
  check(
    `update-unicode:${message}`,
    updateProviderStatus([status("claude", { message })], "codex", { state: "error", version: null, message }),
    [
      { id: "claude", state: "available", version: "1.0", message },
      { id: "codex", state: "error", version: null, message },
    ],
  );
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} provider-status case(s) differ. See ${join(outDir, "report.json")}`);
}
