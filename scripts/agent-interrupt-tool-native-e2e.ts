import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const agentInterruptToolOps = nativeAdapter("agent/agent-interrupt-tool").api;

const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-interrupt-tool-native-e2e");

function libraryFile():
  | "openbot_agent_interrupt_tool.dll"
  | "libopenbot_agent_interrupt_tool.dylib"
  | "libopenbot_agent_interrupt_tool.so" {
  if (process.platform === "win32") return "openbot_agent_interrupt_tool.dll";
  if (process.platform === "darwin") return "libopenbot_agent_interrupt_tool.dylib";
  return "libopenbot_agent_interrupt_tool.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

function directChecks(): void {
  check("ownership", () => {
    const mine = [
      { senderKind: "agent", senderAgentId: "a1" },
      { senderKind: "agent", senderAgentId: "a1" },
    ];
    assert.strictEqual(agentInterruptToolOps.ownedByNative(mine, "a1"), true);
    assert.strictEqual(agentInterruptToolOps.ownedByNative([], "a1"), false);
    assert.strictEqual(
      agentInterruptToolOps.ownedByNative([{ senderKind: "person", senderAgentId: null }], "a1"),
      false,
    );
    assert.strictEqual(agentInterruptToolOps.anySentByNative(mine, "a2"), false);
  });
  check("queued-and-turn", () => {
    assert.deepStrictEqual(
      agentInterruptToolOps.queuedIdsNative(
        [
          {
            id: "d1",
            status: "queued",
            senderKind: "agent",
            senderAgentId: "a1",
            replyToMessageId: null,
            expectsReply: true,
          },
          {
            id: "d2",
            status: "queued",
            senderKind: "agent",
            senderAgentId: "a1",
            replyToMessageId: "m9",
            expectsReply: false,
          },
          {
            id: "d3",
            status: "running",
            senderKind: "agent",
            senderAgentId: "a1",
            replyToMessageId: null,
            expectsReply: true,
          },
        ],
        "a1",
      ),
      ["d1"],
    );
    assert.strictEqual(
      agentInterruptToolOps.activeTurnPickNative({
        snapshotTurnId: null,
        agentId: "a1",
        deliveries: [
          { recipientAgentId: "a2", turnId: "t0", laneNull: true },
          { recipientAgentId: "a1", turnId: "t1", laneNull: true },
        ],
      }),
      "t1",
    );
    assert.strictEqual(agentInterruptToolOps.firstMessageIdNative([{ messageId: "m1" }]), "m1");
    assert.strictEqual(agentInterruptToolOps.firstMessageIdNative([]), null);
  });
  check("notify-text", () => {
    assert.strictEqual(
      agentInterruptToolOps.notifyTextNative({ messageId: "m7", reason: "stop" }),
      "I interrupted your turn for my message m7.\nReason: stop\nDo not resume that work unless I send you a new request. I do not need a result for it, and I do not need a reply to this notice.",
    );
    assert.ok(
      agentInterruptToolOps
        .notifyTextNative({ messageId: null, reason: undefined })
        ?.startsWith("I interrupted the turn that you ran for my message."),
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_AGENT_INTERRUPT_TOOL_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `agent interrupt tool library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_AGENT_INTERRUPT_TOOL_DISABLED = "1";
  const disabledUndefined =
    agentInterruptToolOps.ownedByNative([], "a") === undefined &&
    agentInterruptToolOps.anySentByNative([], "a") === undefined &&
    agentInterruptToolOps.queuedIdsNative([], "a") === undefined &&
    agentInterruptToolOps.activeTurnPickNative({ snapshotTurnId: null, agentId: "a", deliveries: [] }) === undefined &&
    agentInterruptToolOps.notifyTextNative({ messageId: null, reason: undefined }) === undefined &&
    agentInterruptToolOps.firstMessageIdNative([]) === undefined;
  delete process.env.OPENBOT_AGENT_INTERRUPT_TOOL_DISABLED;
  results.push({ name: "direct-disabled-undefined", pass: disabledUndefined });

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
