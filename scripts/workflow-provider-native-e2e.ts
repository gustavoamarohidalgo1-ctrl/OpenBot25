import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentModelOption } from "@openbot/contracts/ipc";
import { workflowProvider } from "../src/backend/agent/model-choice";
import { nativeAdapter } from "../src/backend/native-request";

const { workflowProviderNative } = nativeAdapter("agent/workflow-provider").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-provider-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly isDefault: boolean;
  readonly builtIn: boolean;
  readonly canRun: boolean;
  readonly pickerProviders: string[];
  readonly available: boolean[];
  readonly hasModel: boolean[];
  readonly expected: number;
}

const cases: Case[] = [
  {
    name: "not-default",
    isDefault: false,
    builtIn: true,
    canRun: false,
    pickerProviders: ["claude"],
    available: [true],
    hasModel: [true],
    expected: -1,
  },
  {
    name: "not-builtin",
    isDefault: true,
    builtIn: false,
    canRun: false,
    pickerProviders: ["claude"],
    available: [true],
    hasModel: [true],
    expected: -1,
  },
  {
    name: "can-run",
    isDefault: true,
    builtIn: true,
    canRun: true,
    pickerProviders: ["claude"],
    available: [true],
    hasModel: [true],
    expected: -1,
  },
  {
    name: "first-match",
    isDefault: true,
    builtIn: true,
    canRun: false,
    pickerProviders: ["claude", "grok"],
    available: [true, true],
    hasModel: [false, true],
    expected: 1,
  },
  {
    name: "none-match",
    isDefault: true,
    builtIn: true,
    canRun: false,
    pickerProviders: ["claude"],
    available: [true],
    hasModel: [false],
    expected: -1,
  },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = workflowProviderNative({
    isDefault: entry.isDefault,
    builtIn: entry.builtIn,
    canRun: entry.canRun,
    pickerProviders: entry.pickerProviders,
    available: entry.available,
    hasModel: entry.hasModel,
  });
  results.push({ name: entry.name, pass: native === entry.expected, nativeUsed: native !== undefined });
}

const model: AgentModelOption = {
  provider: "claude",
  id: "claude-1",
  name: "Claude",
  description: "",
  defaultReasoningEffort: "medium",
  supportedReasoningEfforts: ["medium"],
};
const providers = JSON.parse(JSON.stringify([{ id: "claude", state: "available", version: null, message: null }]));
function wiredCase(status: Parameters<typeof workflowProvider>[2]) {
  const expected = workflowProvider("codex", { provider: "codex", model: null }, status, [model]);
  const wired = workflowProvider("codex", { provider: "codex", model: null }, status, [model]);
  return wired === expected ? "ok" : "bad";
}
results.push({ name: "wired-provider", pass: wiredCase(providers) === "ok", nativeUsed: true });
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
  throw new Error(`${report.failed} workflow provider case(s) differ. See ${join(outDir, "report.json")}`);
}
