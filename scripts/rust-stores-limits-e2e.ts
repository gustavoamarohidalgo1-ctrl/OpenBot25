import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { AGENT_MEMORY_CONTEXT_BUDGET_BYTES } from "@openbot/contracts/agent-memory-context";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { DEFAULT_AGENT_MEMORY_LIMIT } from "@openbot/contracts/ipc";
import { fileMethods } from "../src/backend/rust-stores";

interface LimitMethods {
  readonly all: () => Readonly<Record<string, number>>;
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/rust-stores-limits-e2e");
const limits = fileMethods<LimitMethods>("limits").all();
assert.deepEqual(limits, {
  agentName: INPUT_LIMITS.agentName,
  agentTitle: INPUT_LIMITS.agentTitle,
  agentDescription: INPUT_LIMITS.agentDescription,
  hostAgents: INPUT_LIMITS.hostAgents,
  agentTasks: INPUT_LIMITS.agentTasks,
  agentWaits: INPUT_LIMITS.agentWaits,
  agentMemories: DEFAULT_AGENT_MEMORY_LIMIT,
  channelMemories: INPUT_LIMITS.channelMemories,
  messagingMemories: INPUT_LIMITS.messagingMemories,
  memoryText: INPUT_LIMITS.agentMemoryText,
  memoryContextBytes: AGENT_MEMORY_CONTEXT_BUDGET_BYTES,
  agentRoutines: INPUT_LIMITS.agentRoutines,
  routineName: INPUT_LIMITS.routineName,
  routineInstruction: INPUT_LIMITS.routineInstruction,
  routineRunsPage: INPUT_LIMITS.routineRunsPage,
  routineFlowLinks: INPUT_LIMITS.routineFlowLinks,
  messageText: INPUT_LIMITS.messageText,
});
mkdirSync(OUT, { recursive: true });
writeFileSync(join(OUT, "report.json"), `${JSON.stringify({ passed: true, limits }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ passed: true })}\n`);
