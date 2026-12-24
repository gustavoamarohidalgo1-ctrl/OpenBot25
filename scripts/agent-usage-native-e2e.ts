import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ConversationMessage } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { recordUsageMessage } from "../src/backend/database/agent-usage";
import { recordedMessage, reportedCostBasis } from "../src/backend/database/agent-usage-native";
import { databaseRows } from "../src/backend/database/database-rows";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-usage-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function messageOf(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
  return {
    id: "m1",
    author: "user",
    text: "hello",
    createdAt: "2026-06-01T00:00:00.000Z",
    status: "completed",
    turnId: "turn-1",
    ...overrides,
  };
}

const guardCases: Array<{
  name: string;
  message: ConversationMessage;
  expected: boolean;
}> = [
  { name: "user-any-status", message: messageOf({ status: "failed" }), expected: true },
  { name: "system-author", message: messageOf({ author: "system" }), expected: false },
  { name: "assistant-completed", message: messageOf({ author: "assistant", status: "completed" }), expected: true },
  { name: "assistant-streaming", message: messageOf({ author: "assistant", status: "streaming" }), expected: false },
  {
    name: "assistant-agent-message",
    message: messageOf({ author: "assistant", itemType: "agentMessage" }),
    expected: true,
  },
  {
    name: "assistant-final-answer",
    message: messageOf({ author: "assistant", itemType: "final_answer" }),
    expected: true,
  },
  {
    name: "assistant-other-item",
    message: messageOf({ author: "assistant", itemType: "commentary" }),
    expected: false,
  },
  {
    name: "assistant-empty-item",
    message: messageOf({ author: "assistant", itemType: "" }),
    expected: true,
  },
  {
    name: "user-other-item",
    message: messageOf({ author: "user", itemType: "commentary" }),
    expected: true,
  },
];

for (const entry of guardCases) {
  const native = recordedMessage("agent-1", entry.message, "codex", "gpt-5");
  record(
    `guard:${entry.name}`,
    native?.record === entry.expected &&
      (entry.expected
        ? same(native.record ? native.params : null, [
            "agent-1",
            `message:${entry.message.id}`,
            entry.message.turnId ?? "",
            "codex",
            "gpt-5",
            entry.message.author,
            entry.message.createdAt,
            entry.message.createdAt,
          ])
        : true),
    native !== undefined,
  );
}

const noTurn = recordedMessage("agent-1", messageOf({ turnId: undefined }), "claude", "claude-x");
record(
  "guard:no-turn-param",
  noTurn?.record === true && same(noTurn.record ? noTurn.params[2] : null, ""),
  noTurn !== undefined,
);

const basisCases: Array<{ provider: string; expected: string }> = [
  {
    provider: "opencode",
    expected: "OpenCode session cost report; API-equivalent rates, not subscription charges",
  },
  { provider: "grok", expected: "Grok CLI prompt cost report" },
  {
    provider: "pi",
    expected: "Pi session cost report; rates of Pi's model list, not subscription charges",
  },
  {
    provider: "inception",
    expected: "Pi session cost report; rates of Pi's model list, not subscription charges",
  },
  {
    provider: "deepseek",
    expected: "Pi session cost report; rates of Pi's model list, not subscription charges",
  },
  {
    provider: "openrouter",
    expected: "Pi session cost report; rates of Pi's model list, not subscription charges",
  },
  { provider: "acp", expected: "Custom agent session cost report" },
  {
    provider: "claude",
    expected:
      "Claude SDK list-price estimate; https://platform.claude.com/docs/en/about-claude/pricing; verified 2026-09-07",
  },
  {
    provider: "codex",
    expected:
      "Claude SDK list-price estimate; https://platform.claude.com/docs/en/about-claude/pricing; verified 2026-09-07",
  },
];

for (const entry of basisCases) {
  const native = reportedCostBasis(entry.provider);
  record(`basis:${entry.provider}`, native === entry.expected, native !== undefined);
}

async function wiredRun(): Promise<string[]> {
  const root = await mkdtemp(join(tmpdir(), "openbot-agent-usage-native-"));
  const database = new OpenBotDatabase(root);
  await Effect.runPromise(Effect.result(database.initialize()).pipe(Effect.asVoid));
  const db = database.connection;
  const future = "2999-01-01T00:00:00.000Z";
  recordUsageMessage(db, "agent-1", messageOf({ id: "u1", createdAt: future }), "codex", "gpt-5");
  recordUsageMessage(
    db,
    "agent-1",
    messageOf({ id: "s1", author: "assistant", status: "streaming", createdAt: future }),
    "codex",
    "gpt-5",
  );
  recordUsageMessage(
    db,
    "agent-1",
    messageOf({ id: "a1", author: "assistant", itemType: "agentMessage", createdAt: future }),
    "codex",
    "gpt-5",
  );
  recordUsageMessage(
    db,
    "agent-1",
    messageOf({ id: "x1", author: "assistant", itemType: "commentary", createdAt: future }),
    "codex",
    "gpt-5",
  );
  recordUsageMessage(db, "agent-1", messageOf({ id: "y1", author: "system", createdAt: future }), "codex", "gpt-5");
  const rows = databaseRows(
    db
      .prepare(
        "SELECT agent_id, activity_id, turn_id, provider, model, kind, occurred_at FROM agent_usage_activity ORDER BY activity_id",
      )
      .all(),
  );
  database.close();
  return rows.map((row) => String(row.activity_id));
}

const wiredActual = await wiredRun();
record(
  "wired:record-usage-message",
  same(wiredActual, ["message:a1", "message:u1"]),
  true,
);

process.env.OPENBOT_AGENT_USAGE_DISABLED = "1";
let refused = false;
try {
  reportedCostBasis("grok");
} catch {
  refused = true;
}
delete process.env.OPENBOT_AGENT_USAGE_DISABLED;
record("guard:disabled-library", refused, true);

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
  throw new Error(`${report.failed} agent usage case(s) differ. See ${join(outDir, "report.json")}`);
}
