import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import { workflowGenerationError } from "../src/backend/agent/workflow-generation-error";
import { nativeAdapter } from "../src/backend/native-request";

const { generationError } = nativeAdapter("agent/workflow-generation-error").required;
const FALLBACK = "modelFailed";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-provider-refusal-native-e2e");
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

const CASES = [
  { name: "provider-error-kind-auth", found: "authentication", hasCause: true, spentBalance: false, hasReason: false, expected: "signInExpired" },
  { name: "provider-error-kind-busy", found: "rate_limit", hasCause: true, spentBalance: false, hasReason: false, expected: "providerBusy" },
  { name: "provider-error-kind-network", found: "network", hasCause: true, spentBalance: false, hasReason: false, expected: "providerOffline" },
  { name: "provider-error-kind-timeout", found: "timeout", hasCause: true, spentBalance: false, hasReason: false, expected: "timedOut" },
  { name: "refusal-billing", found: "billing", hasCause: true, spentBalance: false, hasReason: false, expected: "providerBilling" },
  { name: "refusal-usage-spent", found: "usage_limit", hasCause: true, spentBalance: true, hasReason: false, expected: "providerBilling" },
  { name: "refusal-usage", found: "usage_limit", hasCause: true, spentBalance: false, hasReason: false, expected: "usageLimitReached" },
  { name: "refusal-permission-reason", found: "permission", hasCause: true, spentBalance: false, hasReason: true, expected: "modelRefusedReason" },
  { name: "refusal-permission", found: "permission", hasCause: true, spentBalance: false, hasReason: false, expected: "modelRefused" },
  { name: "refusal-blocked", found: "content_blocked", hasCause: true, spentBalance: false, hasReason: false, expected: "contentBlocked" },
  { name: "refusal-too-long", found: "context_too_long", hasCause: true, spentBalance: false, hasReason: false, expected: "inputTooLong" },
  { name: "refusal-invalid-reason", found: "invalid_request", hasCause: true, spentBalance: false, hasReason: true, expected: "requestRefusedReason" },
  { name: "refusal-invalid", found: "invalid_request", hasCause: true, spentBalance: false, hasReason: false, expected: "requestRefused" },
  { name: "refusal-no-cause", found: "billing", hasCause: false, spentBalance: false, hasReason: false, expected: FALLBACK },
  { name: "provider-error-kind-none", found: "cancelled", hasCause: true, spentBalance: false, hasReason: false, expected: FALLBACK },
];

for (const { name, found, hasCause, spentBalance, hasReason, expected } of CASES) {
  push(
    results,
    name,
    generationError({
      message: "The model failed.",
      imageUnsupportedMessage: sourceText("error.workflow.modelImageUnsupported"),
      imageTypeMessage: sourceText("error.workflow.modelImageType"),
      profileToolUseMessage: sourceText("error.agent.profileToolUse"),
      causeClassified: found,
      failureClassified: "unknown",
      hasCause,
      spentBalance,
      reason: hasReason ? "The policy refused it." : null,
      providerLabelText: "Claude",
    }),
    expected,
  );
}

const failureWith = (message: string) => new Error("The model failed.", { cause: new Error(message) });
push(
  results,
  "refusal-text-billing",
  workflowGenerationError(failureWith("insufficient credits remaining"), "claude"),
  sourceText("error.workflow.providerBilling"),
);
push(
  results,
  "refusal-null",
  workflowGenerationError(null, "claude"),
  sourceText("error.workflow.modelFailed"),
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
  throw new Error(`${report.failed} provider refusal case(s) differ. See ${join(outDir, "report.json")}`);
}
