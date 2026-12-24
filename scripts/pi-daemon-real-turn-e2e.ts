import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import type { AgentClient } from "../src/backend/agent-client";
import { resolvePiCli } from "../src/backend/cli";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { createPiAgentClient } from "../src/backend/pi-daemon-client";
import { decodeRecordResponse, getArray, getRecord, getString, isRecord } from "../src/backend/protocol";

const OUT = resolve(import.meta.dirname, "../.openbot-build/pi-daemon-real-turn-e2e");
const WORKSPACE = join(OUT, "workspace");
const AGENT_DIR = join(OUT, "agent");
const DEADLINE_MS = 180_000;
const EXPECTED = "daemon-ok";
const MODEL = process.argv.find((arg) => arg.startsWith("--model="))?.slice("--model=".length) ?? "mercury-3";

interface Scenario {
  model: string;
  modelsCount: number;
  threadIdPrefix: string;
  turnIdPrefix: string;
  completedStatus: string;
  providerRefused: boolean;
  notifications: string[];
  errors: string[];
  replyTexts: string[];
  usageNotifications: number;
  elapsedMs: number;
}

async function runScenario(client: AgentClient): Promise<Scenario> {
  const startedAt = Date.now();
  const replyTexts: string[] = [];
  const errors: string[] = [];
  const notifications: string[] = [];
  let usageNotifications = 0;
  let completedStatus = "";
  let turnId = "";
  client.on("notification", (notification) => {
    notifications.push(notification.method);
    const params = notification.params;
    if (!isRecord(params)) return;
    if (notification.method === "openbot/usage" || notification.method === "thread/tokenUsage/updated")
      usageNotifications += 1;
    if (notification.method === "turn/started") {
      turnId = getString(getRecord(params, "turn"), "id") ?? turnId;
    }
    if (notification.method === "item/completed") {
      const item = params.item;
      if (isRecord(item) && item.type === "agentMessage") {
        const text = getString(item, "text");
        if (text) replyTexts.push(text);
        else if (Array.isArray(item.content)) {
          for (const part of item.content) {
            if (isRecord(part) && isString(part.text)) replyTexts.push(part.text);
          }
        }
      }
    }
    if (notification.method === "turn/completed") {
      const turn = getRecord(params, "turn");
      completedStatus = getString(turn, "status") ?? "";
      const turnError = getString(getRecord(turn, "error"), "message");
      if (turnError) errors.push(turnError);
    }
    if (notification.method === "error") {
      const message = getString(getRecord(params, "error"), "message") ?? getString(params, "message");
      if (message) errors.push(message);
    }
  });
  client.on("request", (request) => {
    if (request.method === "item/tool/call") {
      client.respond(request.id, {
        contentItems: [{ type: "inputText", text: "Not available here." }],
        success: false,
      });
    } else {
      client.respond(request.id, { decision: "accept" });
    }
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const models = await request("model/list", {});
    const modelsCount = getArray(models, "data").length;
    const started = await request("thread/start", {
      cwd: WORKSPACE,
      model: MODEL,
      developerInstructions: "You are a test assistant. Reply briefly without tools.",
      dynamicTools: [],
    });
    const threadId = getString(getRecord(started, "thread"), "id");
    assert.ok(threadId, `thread/start returned no thread id`);
    await request("turn/start", {
      threadId,
      model: MODEL,
      input: [{ type: "text", text: `Reply with exactly this word and nothing else: ${EXPECTED}`, text_elements: [] }],
    });
    const deadline = Date.now() + DEADLINE_MS;
    while (completedStatus === "") {
      if (Date.now() > deadline) throw new Error(`turn did not complete in ${DEADLINE_MS} ms.`);
      await new Promise((resolveSleep) => setTimeout(resolveSleep, 25));
    }
    assert.ok(turnId, `turn/started returned no turn id`);
    const providerRefused = completedStatus === "failed" && /usage limit|rate limit|quota|429/iu.test(errors.join(" "));
    if (!providerRefused) {
      assert.equal(
        completedStatus,
        "completed",
        `turn ended with status ${completedStatus}: ${errors.join(" | ").slice(0, 500)}`,
      );
      const joined = replyTexts.join("\n");
      assert.ok(joined.includes(EXPECTED), `reply did not include ${EXPECTED}: ${joined.slice(0, 200)}`);
    }
    return {
      model: MODEL,
      modelsCount,
      threadIdPrefix: threadId.slice(0, 8),
      turnIdPrefix: turnId.slice(0, 8),
      completedStatus,
      providerRefused,
      notifications,
      errors,
      replyTexts,
      usageNotifications,
      elapsedMs: Date.now() - startedAt,
    };
  } finally {
    await runCauseEffect(client.stop()).catch(() => undefined);
  }
}

async function main(): Promise<void> {
  await mkdir(WORKSPACE, { recursive: true });
  await mkdir(AGENT_DIR, { recursive: true });
  await writeFile(join(AGENT_DIR, "auth.json"), "{}\n");
  process.env.PI_CODING_AGENT_DIR = AGENT_DIR;
  const key = process.env.INCEPTION_API_KEY?.trim();
  assert.ok(key, "Set INCEPTION_API_KEY to an Inception key.");
  delete process.env.INCEPTION_API_KEY;
  const cli = await runCauseEffect(resolvePiCli({ bundledExecutable: process.env.PI_CLI }));
  const client = createPiAgentClient(cli, {
    requestTimeoutMs: 120_000,
    keyProvider: { id: "inception", apiKey: () => key },
    providerStateDirectory: join(OUT, "state"),
    mcpServers: () => [],
  });
  const turn = await runScenario(client);
  const report = {
    ok: !turn.providerRefused,
    cliVersion: cli.version,
    cliExecutable: cli.executable,
    turn,
  };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report)}\n`);
  if (!report.ok) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
