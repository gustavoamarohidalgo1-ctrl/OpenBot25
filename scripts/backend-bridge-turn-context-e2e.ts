import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { TurnContext } from "../src/backend/agent/turn-context";

const out = join(import.meta.dirname, "..", ".openbot-build", "backend-bridge-turn-context-e2e");
mkdirSync(out, { recursive: true });

const params = {
  memoryContext: {
    memories: [{ id: "m1", text: "Remember this", origin: "manual", site: "example.com" }],
    storedCount: 1,
    limit: 20,
  },
  sectionTeammates: { name: "Team", members: [{ id: "a1", name: "Agent", title: "Helper" }] },
  instructionsFile: { fileName: "AGENTS.md", text: "Use this rule.", truncated: false },
  savedLogins: true,
  agentContext: "Agent context",
  turnStyleReminder: true,
};

const cases: string[] = [];

const context = new TurnContext();
context.set("thread-1", params, false);
const first = context.take("thread-1");
assert.equal(first.length, 6);
assert.ok(first.some((block) => block.startsWith("<openbot_agent_context>")));
assert.ok(first.some((block) => block.startsWith("<openbot_saved_memories>")));
assert.ok(first.some((block) => block.startsWith("<openbot_section_teammates>")));
assert.ok(first.some((block) => block.startsWith("<openbot_agent_instructions>")));
assert.ok(first.some((block) => block.startsWith("<openbot_saved_logins>")));
assert.ok(first.some((block) => block.startsWith("<openbot_turn_style>")));
assert.deepEqual(context.take("thread-1"), [
  "<openbot_turn_style>\nBefore your first tool call, write one plain line: what you understood and check first, not which tool, in the user's reply language. User instruction files come first: if they forbid status lines, skip them.\n</openbot_turn_style>",
]);
cases.push("set-and-take");

context.noteStop("thread-1", { openBotStopNote: "stop note" });
assert.ok(context.take("thread-1").includes("stop note"));
assert.ok(!context.take("thread-1").includes("stop note"));
cases.push("stop-note");

context.resend("thread-1");
assert.ok(context.take("thread-1").length >= 5);
cases.push("resend");

context.noteCompaction("thread-1");
assert.ok(context.take("thread-1").some((block) => block.startsWith("<openbot_reply_language>")));
cases.push("compaction");

context.forget("thread-1");
assert.deepEqual(context.take("thread-1"), []);
cases.push("forget");

const memoryOff = new TurnContext();
memoryOff.set("thread-2", params, false);
memoryOff.take("thread-2");
memoryOff.set("thread-2", {}, false);
const offBlocks = memoryOff.take("thread-2");
assert.ok(offBlocks.some((block) => block.startsWith("<openbot_saved_memories")));
assert.ok(!offBlocks.some((block) => block.startsWith("<openbot_agent_context>")));
cases.push("memory-off");

writeFileSync(join(out, "report.json"), `${JSON.stringify({ ok: true, cases }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: true, cases })}\n`);
