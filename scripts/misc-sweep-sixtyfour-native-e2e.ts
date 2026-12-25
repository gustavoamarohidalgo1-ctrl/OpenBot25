import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { nativeInlineAdapter } from "../src/backend/native-request";

const attentionRegistryOps = nativeInlineAdapter(
  "agent/attention-registry",
  "openbot_native_attention_registry_v1",
).api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-sixtyfour-native-e2e");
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
  "hidden-bounds",
  browserHostOps.hiddenBoundsDecisionNative({
    hasBounds: true,
    isMainWindow: true,
    validatedWidth: 800,
    validatedHeight: 600,
    minWidth: 100,
    minHeight: 100,
  }),
  { code: "bounds", width: 800, height: 600 },
);
push(
  results,
  "has-attention",
  attentionRegistryOps.hasAttentionNative({
    prompts: [],
    approvals: [{ threadMatch: true, turnMatch: true }],
    takeovers: [],
  }),
  { has: true },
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
  throw new Error(`${report.failed} misc sweep sixtyfour case(s) differ. See ${join(outDir, "report.json")}`);
}
