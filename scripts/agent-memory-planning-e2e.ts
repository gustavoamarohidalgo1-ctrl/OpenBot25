import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { AGENT_MEMORY_CONTEXT_BUDGET_BYTES, essentialMemoryBytes } from "@openbot/contracts/agent-memory-context";
import type { AgentMemory, AgentMemorySelection } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { bridgeValue } from "../src/backend/rust-backend";

type Memory = Pick<AgentMemory, "id" | "text" | "origin" | "site">;
type Inclusion = AgentMemorySelection["inclusion"];
type Change = { readonly memoryId: string; readonly expectedRevision: number; readonly inclusion: Inclusion };

function memory(id: string, text: string): Memory {
  return { id, text, origin: "manual" };
}

function selection(memoryId: string, inclusion: Inclusion = "searchable", userControlled = false): AgentMemorySelection {
  return { memoryId, inclusion, userControlled, revision: 4 };
}

function change(item: Memory, inclusion: Inclusion = "essential"): Change {
  return { memoryId: item.id, expectedRevision: 4, inclusion };
}

const passed: string[] = [];
function check(name: string, actual: unknown, expected: unknown) {
  assert.deepStrictEqual(actual, expected, name);
  passed.push(name);
}

const flow = (action: string, fields: object = {}) =>
  bridgeValue(JSON.parse(JSON.stringify({ op: `memoryFlow.${action}`, ...fields })));

function plan(
  memories: readonly Memory[],
  selections: readonly AgentMemorySelection[],
  changes: readonly Change[],
  staged: readonly object[] = [],
): unknown {
  const created = flow("create");
  assert.ok(isDynamicRecord(created));
  const { instance } = created;
  const shared = { instance, agentId: "agent", turnId: "turn", memories, selections };
  try {
    for (const [index, { site, ...args }] of staged.map((entry) => ({ site: undefined, ...entry })).entries()) {
      const saved = flow("remember", { ...shared, callId: `staged-${index}`, args, site, memoryLimit: 1000, textLimit: 5000, noteText: "" });
      assert.ok(isDynamicRecord(saved));
      assert.equal(saved.kind, "stage");
    }
    return flow("selectionPlan", { ...shared, callId: "selection", changes });
  } finally {
    flow("drop", { instance });
  }
}

const a = memory("a", "one");
const b = memory("b", "two");
const c = memory("c", "three");
const first = selection(a.id, "essential");
const locked = selection(b.id, "essential", true);
const selections = [first, locked];
const base = [a, b, c];
const selectA = change(a);
const selectB = change(b);
check("A missing selection conflicts", plan(base, selections, [change(c)]), "conflict");
check("A missing memory conflicts", plan([b, c], selections, [selectA]), "conflict");
check("Repeated IDs conflict", plan(base, selections, [selectA, selectA]), "conflict");
check(
  "A stale revision takes priority over user control",
  plan(base, selections, [{ ...selectB, expectedRevision: 3 }]),
  "conflict",
);
check("The first error wins", plan(base, selections, [selectB, change(c)]), "userControlled");

const entries = Array.from({ length: 17 }, (_, index) => memory(`row-${index}`, `é🙂"\n${index}`));
const remaining = AGENT_MEMORY_CONTEXT_BUDGET_BYTES - essentialMemoryBytes(entries);
for (const [index, item] of entries.entries()) {
  item.text += "x".repeat(Math.floor(remaining / entries.length) + Number(index < remaining % entries.length));
}
const last = entries.at(-1);
const oldest = entries[0];
assert.ok(last);
assert.ok(oldest);
const rows = entries.map((item) => selection(item.id, item === last ? "searchable" : "essential"));
const over = [...entries.slice(0, -1), { ...last, text: `${last.text}!` }];
check("The exact UTF-8 limit is permitted", plan(entries, rows, [change(last)]), "ok");
check("One byte more exceeds the budget", plan(over, rows, [change(last)]), "essentialBudget");
check(
  "A later removal can free space in the same request",
  plan(over, rows, [change(last), change(oldest, "searchable")]),
  "ok",
);
check(
  "The site of an existing essential memory counts toward the budget",
  plan([{ ...oldest, site: "saved.example" }, ...entries.slice(1)], rows, [change(last)]),
  "essentialBudget",
);
const update = { memoryId: oldest.id, text: oldest.text, inclusion: "essential" };
check(
  "A newly staged site counts toward the budget",
  plan(entries, rows, [change(last)], [{ ...update, site: "staged.example" }]),
  "essentialBudget",
);

const output = resolve(import.meta.dirname, "..", ".openbot-build", "agent-memory-planning-e2e");
mkdirSync(output, { recursive: true });
writeFileSync(resolve(output, "report.json"), `${JSON.stringify({ count: passed.length, passed }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: passed.length, failed: 0 })}\n`);
