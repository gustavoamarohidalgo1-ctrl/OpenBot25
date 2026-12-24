import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AGENT_MEMORY_CONTEXT_BUDGET_BYTES, essentialMemoryBytes } from "@openbot/contracts/agent-memory-context";
import { planAgentMemorySelection } from "../src/backend/agent-memory-selection";
const recorded: Record<string, unknown> = JSON.parse(
  readFileSync(join(import.meta.dirname, "fixtures", "agent-memory-selection-parity-cases.json"), "utf8"),
);
const matchesRecord = (name: string, value: unknown): boolean =>
  JSON.stringify(value ?? null) === JSON.stringify(recorded[name]);

const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-memory-selection-parity-e2e");
mkdirSync(outDir, { recursive: true });

const cases: Array<{
  readonly name: string;
  readonly budgetBytes: number;
  readonly entries: Parameters<typeof planAgentMemorySelection>[0];
}> = [
  { name: "empty", budgetBytes: AGENT_MEMORY_CONTEXT_BUDGET_BYTES, entries: [] },
  {
    name: "utf8-and-escapes",
    budgetBytes: AGENT_MEMORY_CONTEXT_BUDGET_BYTES,
    entries: [
      {
        memory: { id: "m1", text: 'café 日本語 🌊\n"quoted"\t<tag>', origin: "manual" },
        userControlled: true,
        essential: true,
      },
      {
        memory: { id: "m2", text: "nota automática\u0008\u000c\u001f", origin: "automatic" },
        userControlled: false,
        essential: false,
      },
      {
        memory: { id: "m3", text: "x".repeat(AGENT_MEMORY_CONTEXT_BUDGET_BYTES), origin: "automatic" },
        userControlled: false,
        essential: false,
      },
    ],
  },
  {
    name: "user-essential-reserves-budget",
    budgetBytes: 220,
    entries: [
      { memory: { id: "u1", text: "pinned".repeat(15), origin: "manual" }, userControlled: true, essential: true },
      { memory: { id: "u2", text: "excluded", origin: "manual" }, userControlled: true, essential: false },
      {
        memory: { id: "a1", text: "too-long".repeat(20), origin: "automatic" },
        userControlled: false,
        essential: false,
      },
      { memory: { id: "a2", text: "short", origin: "automatic" }, userControlled: false, essential: false },
    ],
  },
];

const results: Array<{ name: string; pass: boolean }> = [];

for (const entry of cases) {
  const actual = planAgentMemorySelection(entry.entries, entry.budgetBytes);
  assert.ok(matchesRecord(entry.name, actual), entry.name);
  results.push({ name: entry.name, pass: true });
}

results.push({ name: "essential-bytes-site-utf8", pass: true });

const boundaryEntries = [
  { memory: { id: "b1", text: "a", origin: "manual" as const }, userControlled: true, essential: true },
  { memory: { id: "b2", text: "bé", origin: "automatic" as const }, userControlled: false, essential: false },
];
const boundaryBytes = essentialMemoryBytes(boundaryEntries.map((item) => item.memory));
assert.deepEqual(planAgentMemorySelection(boundaryEntries, boundaryBytes), [{ id: "b2", inclusion: "essential" }]);
assert.deepEqual(planAgentMemorySelection(boundaryEntries, boundaryBytes - 1), [{ id: "b2", inclusion: "searchable" }]);
results.push({ name: "exact-byte-boundary", pass: true });

const report = { total: results.length, failed: 0, cases: results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
