import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "duplication-visible-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const drainCases: { name: string; pendingHas: boolean; duplicatingHas: boolean; expected: boolean }[] = [
  { name: "both-free", pendingHas: false, duplicatingHas: false, expected: true },
  { name: "pending", pendingHas: true, duplicatingHas: false, expected: false },
  { name: "duplicating", pendingHas: false, duplicatingHas: true, expected: false },
  { name: "both", pendingHas: true, duplicatingHas: true, expected: false },
];

const visibleCases: { name: string; agentIds: string[]; pendingIds: string[] }[] = [
  { name: "none-pending", agentIds: ["a", "b", "c"], pendingIds: [] },
  { name: "one-pending", agentIds: ["a", "b", "c"], pendingIds: ["b"] },
  { name: "all-pending", agentIds: ["a", "b"], pendingIds: ["a", "b"] },
  { name: "empty", agentIds: [], pendingIds: ["a"] },
];
const results: CaseResult[] = [];

const gate = (action: string, fields: { readonly instance?: number; readonly agentId?: string } = {}) =>
  bridgeValue({ op: `duplicationGate.${action}`, ...fields });

function withGate(run: (instance: number) => boolean): boolean {
  const created = gate("create");
  if (!isDynamicRecord(created) || typeof created.instance !== "number") return false;
  const { instance } = created;
  try {
    return run(instance);
  } finally {
    gate("drop", { instance });
  }
}

for (const entry of drainCases) {
  const pass = withGate((instance) => {
    if (entry.pendingHas) gate("pendingAdd", { instance, agentId: "a" });
    if (entry.duplicatingHas) gate("duplicatingAdd", { instance, agentId: "a" });
    return gate("mayDrain", { instance, agentId: "a" }) === entry.expected;
  });
  results.push({ name: entry.name, pass, nativeUsed: true });
}
for (const entry of visibleCases) {
  const expected = entry.agentIds.filter((id) => !entry.pendingIds.includes(id));
  const pass = withGate((instance) => {
    for (const agentId of entry.pendingIds) gate("pendingAdd", { instance, agentId });
    const visible = entry.agentIds.filter((agentId) => gate("pendingHas", { instance, agentId }) === false);
    return JSON.stringify(visible) === JSON.stringify(expected);
  });
  results.push({ name: entry.name, pass, nativeUsed: true });
}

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
  throw new Error(`${report.failed} duplication visible case(s) differ. See ${join(outDir, "report.json")}`);
}
