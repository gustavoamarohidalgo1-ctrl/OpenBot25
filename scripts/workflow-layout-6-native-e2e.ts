import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as workflowLayoutOps } from "../src/backend/workflows/workflow-layout-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-layout-6-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map((entry) => canonical(entry)).join(",")}]`;
  if (typeof value === "object" && value !== null) {
    const entries = Object.entries(value).sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0));
    return `{${entries.map(([key, entry]) => `${JSON.stringify(key)}:${canonical(entry)}`).join(",")}}`;
  }
  return JSON.stringify(value) ?? "null";
}
const results: CaseResult[] = [];
const settings = { short: "hi", count: 3, long: "x".repeat(700) };
const sources = [
  { from: "node-a", type: "text", stepId: "step-1" },
  { from: "node-b", type: "number" },
];
const nativeText = workflowLayoutOps.compactSettingsNative(settings, sources);
let native: unknown;
try {
  native = nativeText ? JSON.parse(nativeText) : undefined;
} catch {
  native = undefined;
}
const expected = {
  settings: { short: "hi", count: 3, long: `${"x".repeat(600)}… (cut)` },
  inputs: [
    { from: "node-a", type: "text", stepId: "step-1" },
    { from: "node-b", type: "number" },
  ],
};
results.push({
  name: "compact-settings",
  pass: canonical(native) === canonical(expected),
  nativeUsed: nativeText !== undefined,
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
  throw new Error(`${report.failed} workflow layout 6 case(s) differ. See ${join(outDir, "report.json")}`);
}
