import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { AcpClient } from "../src/backend/acp-daemon-client";
import type { AgentClient } from "../src/backend/agent-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeRecordResponse, getArray, getRecord, getString, isRecord } from "../src/backend/protocol";
import { NO_PROVIDER_CREDENTIALS, requireProviderDriver } from "../src/backend/provider-drivers";

const OUT = resolve(import.meta.dirname, "../.openbot-build/opencode-driver-real-turn-e2e");
const WORKSPACE = join(OUT, "workspace");
const DEADLINE_MS = 180_000;

interface Scenario {
  label: string;
  clientClass: string;
  modelsCount: number;
  steersTurns: unknown;
  rateLimitsShape: string;
  steerAccepted: boolean;
  completedStatus: string;
  replyHasCountEnd: boolean;
  replyHasSteerText: boolean;
}

function resolveOpencodeBinary(): string | null {
  const candidates = [
    process.env.OPENCODE_BIN,
    "/opt/homebrew/bin/opencode",
    join(homedir(), ".opencode/bin/opencode"),
    "/usr/local/bin/opencode",
  ].filter((candidate): candidate is string => Boolean(candidate));
  return candidates.find((candidate) => existsSync(candidate)) ?? null;
}

async function runScenario(label: string, client: AgentClient): Promise<Scenario> {
  const replyTexts: string[] = [];
  let completedStatus = "";
  client.on("notification", (notification) => {
    const params = notification.params;
    if (!isRecord(params)) return;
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
    if (notification.method === "item/agentMessage/delta" && isString(params.delta)) {
      replyTexts.push(params.delta);
    }
    if (notification.method === "turn/completed") {
      completedStatus = getString(getRecord(params, "turn"), "status") ?? "";
    }
  });
  client.on("request", (request) => {
    client.respond(request.id, { decision: "accept", outcome: { outcome: "selected", optionId: "allow_once" } });
  });
  try {
    client.start();
    const request = (method: string, params: unknown) =>
      runCauseEffect(client.request(method, params, decodeRecordResponse));
    await request("initialize", {});
    const models = await request("model/list", {});
    const data = getArray(models, "data");
    const first = isRecord(data[0]) ? data[0] : {};
    const model = getString(first, "model") ?? "default";
    const rate = await request("account/rateLimits/read", { model });
    const started = await request("thread/start", { cwd: WORKSPACE, model, dynamicTools: [] });
    const threadId = getString(getRecord(started, "thread"), "id") ?? "";
    assert.ok(threadId, `${label} thread id`);
    await request("turn/start", {
      threadId,
      clientTurnId: "real-steer-1",
      model,
      input: [
        {
          type: "text",
          text: "Count from 1 to 300, one number per line. Do not stop early and do not add any commentary.",
        },
      ],
    });
    const replySoFar = () => replyTexts.join("").length;
    const outputDeadline = Date.now() + 10_000;
    while (replySoFar() === 0 && !completedStatus && Date.now() < outputDeadline) {
      await new Promise((resolveSleep) => setTimeout(resolveSleep, 100));
    }
    let steerAccepted = false;
    if (!completedStatus) {
      const steer = await request("turn/steer", {
        threadId,
        expectedTurnId: "real-steer-1",
        clientUserMessageId: "real-steer-msg-1",
        input: [{ type: "text", text: "Stop counting and reply with exactly: done-steering" }],
      }).catch(() => null);
      steerAccepted = steer !== null && getString(getRecord(steer, "turn"), "id") === "real-steer-1";
      if (!steerAccepted) {
        const byTurn = getString(steer ?? {}, "turnId");
        steerAccepted = byTurn === "real-steer-1";
      }
    }
    const deadline = Date.now() + DEADLINE_MS;
    while (!completedStatus && Date.now() < deadline) {
      await new Promise((resolveSleep) => setTimeout(resolveSleep, 250));
    }
    const reply = replyTexts.join("");
    return {
      label,
      clientClass: client.constructor.name,
      modelsCount: data.length,
      steersTurns: models.steersTurns ?? null,
      rateLimitsShape: JSON.stringify({
        rateLimits: getRecord(rate, "rateLimits"),
        rateLimitsByLimitId: rate.rateLimitsByLimitId ?? null,
      }),
      steerAccepted,
      completedStatus,
      replyHasCountEnd: reply.includes("300"),
      replyHasSteerText: reply.includes("done-steering"),
    };
  } finally {
    await runCauseEffect(client.stop()).catch(() => undefined);
  }
}

async function main(): Promise<void> {
  await mkdir(WORKSPACE, { recursive: true });
  const opencode = resolveOpencodeBinary();
  if (!opencode) {
    const report = { ok: true, skipped: "opencode binary not found" };
    await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(report)}\n`);
    return;
  }
  const driver = requireProviderDriver("opencode");
  const cli = await runCauseEffect(driver.resolveCli());
  const client = driver.createClient(cli, 120_000, NO_PROVIDER_CREDENTIALS, undefined);
  assert.ok(client instanceof AcpClient, "The driver must make the Rust ACP client.");
  const turn = await runScenario("rust", client);
  assert.equal(turn.completedStatus, "completed");
  assert.equal(turn.steersTurns, true);
  assert.ok(turn.steerAccepted);
  assert.ok(turn.replyHasSteerText);
  const report = { ok: true, opencode, turn };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report)}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
