import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  AgentProcessExitError,
  type AgentProvider,
  fixedContextCompaction,
  reportsMissingClaudeSession,
  reportsMissingProcessorFeature,
  unsupportedKernelReason,
} from "../src/backend/agent-client";
import { nativeInlineAdapter } from "../src/backend/native-request";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "agent-client-native-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);
const agentClientOps = nativeInlineAdapter("agent-client", "openbot_native_agent_client_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-client-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  results.push({ name, pass: matchesRecord(name, run()) });
}

const providerCases: readonly AgentProvider[] = ["claude", "acp", "codex", "pi"];
for (const [index, provider] of providerCases.entries()) {
  compare(`compaction-${index}`, () => fixedContextCompaction(provider));
}

const claudeCases: unknown[] = [
  new Error("No conversation found with session ID: abc"),
  new Error("prefix No conversation found with session ID suffix"),
  new Error("xNo conversation found with session ID"),
  new Error("No conversation found with session IDX"),
  "No conversation found with session ID",
  42,
  null,
  new Error("other"),
];
for (const [index, cause] of claudeCases.entries()) {
  compare(`missing-claude-${index}`, () => reportsMissingClaudeSession(cause));
}

const processorCases: Array<{ readonly output: string; readonly illegal: boolean }> = [
  { output: "error: this CPU is missing AVX support, which Bun requires", illegal: false },
  { output: "this CPU is missing AVX512 support that Bun requires!", illegal: false },
  { output: "compiled with AVX enabled, but this feature is not available", illegal: true },
  { output: "compiled with AVX enabled, but this feature is not available", illegal: false },
  { output: "compiled with AVX enabled, but this feature is not availablex", illegal: true },
  { output: "xcompiled with AVX enabled, but this feature is not available", illegal: true },
  { output: "THIS CPU IS MISSING AVX SUPPORT, WHICH BUN REQUIRES", illegal: false },
  { output: "this CPU is missing AVX support which Bun requires", illegal: false },
  { output: "unrelated output", illegal: true },
];
for (const [index, entry] of processorCases.entries()) {
  compare(`missing-processor-${index}`, () => reportsMissingProcessorFeature(entry.output, entry.illegal));
}

const kernelCases: readonly string[] = [
  "page-size.cc mismatch",
  "Compile-time page size does not match",
  "AF_INET6 unavailable",
  "enforce_kernel_ipv6_support missing",
  "page-size.cc and AF_INET6 both",
  "page-size.ccx",
  "af_inet6 lower",
  "nothing relevant",
];
for (const [index, output] of kernelCases.entries()) {
  compare(`kernel-reason-${index}`, () => unsupportedKernelReason(output));
}

results.push({
  name: "direct-facades",
  pass:
    agentClientOps.fixedContextCompactionNative("claude") === "native" &&
    agentClientOps.fixedContextCompactionNative("acp") === "unsupported" &&
    agentClientOps.fixedContextCompactionNative("codex") === null &&
    agentClientOps.missingClaudeSessionNative("No conversation found with session ID: x") === true &&
    agentClientOps.kernelReasonNative("AF_INET6 down") === "error.provider.ipv6Missing",
});

const detailCases: Array<{ readonly detail: string | null; readonly redact: (text: string) => string }> = [
  { detail: null, redact: (text) => text },
  { detail: "", redact: (text) => text },
  { detail: "abc", redact: (text) => text },
  { detail: "x".repeat(400), redact: (text) => text },
  { detail: "secret", redact: (text) => text.toUpperCase() },
  { detail: "keep", redact: () => "" },
];
for (const [index, entry] of detailCases.entries()) {
  compare(`exit-detail-${index}`, () => {
    const original = new AgentProcessExitError("process exited", entry.detail);
    const result = original.withDetail(entry.redact);
    return { message: result.message, name: result.name, same: result === original };
  });
}

results.push({
  name: "direct-exit-detail",
  pass:
    agentClientOps.exitDetailNative("msg", "abc") === "msg abc" &&
    agentClientOps.exitDetailNative("msg", null) === null &&
    agentClientOps.exitDetailNative("msg", "y".repeat(400)) === `msg ${"y".repeat(300)}`,
});

results.push({
  name: "spanish-exit-detail",
  pass:
    agentClientOps.exitDetailNative("msg", "falló la canción “ñ” 😀") === "msg falló la canción “ñ” 😀" &&
    agentClientOps.exitDetailNative("msg", `${"ñ".repeat(299)}😀`) === `msg ${"ñ".repeat(299)}`,
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} agent-client case(s) differ. See ${join(outDir, "report.json")}`);
}
