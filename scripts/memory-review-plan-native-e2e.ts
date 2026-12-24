import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import type { MemoryReviewOperation } from "../src/backend/agent/memory-review-prompt";
import { bridgeValue } from "../src/backend/rust-backend";

const day = (number: number) => `2026-01-0${number}T00:00:00.000Z`;
const memory = (id: string, text: string, number: number) => ({
  id,
  text,
  agentId: "agent",
  origin: "automatic",
  createdAt: day(number),
  updatedAt: day(number),
});
const memories = [
  memory("m1", "Old fact", 1),
  memory("m2", "Old text", 2),
  memory("m3", "Chosen by the user", 3),
  memory("m4", "Already saved", 4),
];
const selections = memories.map(({ id }) => ({
  memoryId: id,
  inclusion: "searchable",
  userControlled: id === "m3",
  revision: 0,
}));

function flow(action: string, fields: DynamicRecord = {}): DynamicRecord {
  const value = bridgeValue({ op: `memoryFlow.${action}`, ...fields });
  assert.ok(isDynamicRecord(value), `memoryFlow.${action} gave no record.`);
  return value;
}

function review(operations: MemoryReviewOperation[], { current = memories, clear = false } = {}) {
  const { instance } = flow("create");
  try {
    const owner = { instance, agentId: "agent" };
    const base = flow("reviewBase", { ...owner, memories, selections, limit: 100 });
    if (clear) bridgeValue({ op: "memoryFlow.epochBump", ...owner });
    return flow("reviewApply", { ...owner, epoch: base.epoch, base, operations, memories: current });
  } finally {
    bridgeValue({ op: "memoryFlow.drop", instance });
  }
}

const operations: MemoryReviewOperation[] = [
  { type: "add", text: "Likes tea", inclusion: "essential" },
  { type: "forget", memoryId: "m1" },
  { type: "update", memoryId: "m2", text: "New text", site: "proj" },
  { type: "add", text: "Already saved", inclusion: "searchable" },
  { type: "forget", memoryId: "m3" },
];
const forgetFirst = { index: 0, tool: "forget_memory", arguments: { memoryId: "m1" } };
const updateSecond = { index: 2, tool: "remember", arguments: { memoryId: "m2", text: "New text", site: "proj" } };
const addTea = { index: 3, tool: "remember", arguments: { text: "Likes tea", inclusion: "essential" } };

const cases = [
  {
    name: "review-plan",
    run: () => review(operations),
    expected: { calls: [forgetFirst, updateSecond, addTea], mismatch: false },
  },
  {
    name: "review-plan-lowercase-duplicate",
    run: () => review([{ type: "add", text: "already saved", inclusion: "searchable" }]),
    expected: { calls: [], mismatch: false },
  },
  {
    name: "review-plan-spaces-duplicate",
    run: () => review([{ type: "add", text: "  Already \n  saved ", inclusion: "searchable" }]),
    expected: { calls: [], mismatch: false },
  },
  {
    name: "review-plan-changed-memory",
    run: () => review(operations.slice(0, 3), { current: [memory("m1", "Newer fact", 5), ...memories.slice(1)] }),
    expected: {
      calls: [
        { ...updateSecond, index: 1 },
        { ...addTea, index: 2 },
      ],
      mismatch: false,
    },
  },
  {
    name: "review-plan-epoch-changed",
    run: () => review(operations, { clear: true }),
    expected: { calls: [], mismatch: true },
  },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  return pass ? { name, pass } : { name, pass, actual, expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "memory-review-plan-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(
  failed,
  0,
  `${failed} memory-review-plan-native-e2e case(s) differ. See ${join(directory, "report.json")}`,
);
