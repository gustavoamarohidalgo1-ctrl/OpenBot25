import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import type { AgentClient } from "../src/backend/agent-client";
import { resolveCodexCli } from "../src/backend/cli";
import { createCodexAppServerClient } from "../src/backend/codex-daemon-client";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { decodeAccountReadResult, decodeRecordResponse, getRecord, getString, isRecord } from "../src/backend/protocol";

const OUT = resolve(import.meta.dirname, "../.openbot-build/codex-daemon-real-turn-e2e");
const WORKSPACE = join(OUT, "workspace");
const DEADLINE_MS = 180_000;
const EXPECTED = "daemon-ok";

interface Scenario {
  label: string;
  accountType: string;
  threadIdPrefix: string;
  completedStatus: string;
  providerRefused: boolean;
  notifications: string[];
  errors: string[];
  replyTexts: string[];
  usageNotifications: number;
  elapsedMs: number;
}

async function runScenario(label: string, client: AgentClient): Promise<Scenario> {
  const startedAt = Date.now();
  const replyTexts: string[] = [];
  const errors: string[] = [];
  const notifications: string[] = [];
  let usageNotifications = 0;
  let completedStatus = "";
  client.on("notification", (notification) => {
    notifications.push(notification.method);
    const params = notification.params;
    if (!isRecord(params)) return;
    if (notification.method === "thread/tokenUsage/updated") usageNotifications += 1;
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
      const message = getString(params, "message");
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
    await request("initialize", {
      clientInfo: { name: "openbot", title: "OpenBot", version: "0.0.0" },
      capabilities: { experimentalApi: true },
    });
    client.notify("initialized");
    const account = await runCauseEffect(
      client.request("account/read", { refreshToken: false }, decodeAccountReadResult),
    );
    assert.ok(account.account?.type, `${label}: no ChatGPT account`);
    const started = await request("thread/start", {
      cwd: WORKSPACE,
      approvalPolicy: "on-request",
      sandbox: "danger-full-access",
      developerInstructions: "You are a test assistant. Reply briefly without tools.",
      serviceName: "openbot",
    });
    const thread = getRecord(started, "thread");
    const threadId = getString(thread, "id");
    assert.ok(threadId, `${label}: thread/start returned no thread id`);
    await request("turn/start", {
      threadId,
      input: [{ type: "text", text: `Reply with exactly this word and nothing else: ${EXPECTED}` }],
    });
    const deadline = Date.now() + DEADLINE_MS;
    while (completedStatus === "") {
      if (Date.now() > deadline) throw new Error(`${label}: turn did not complete in ${DEADLINE_MS} ms.`);
      await new Promise((resolveSleep) => setTimeout(resolveSleep, 25));
    }
    const providerRefused = completedStatus === "failed" && /usage limit/iu.test(errors.join(" "));
    if (!providerRefused) {
      assert.equal(
        completedStatus,
        "completed",
        `${label}: turn ended with status ${completedStatus}: ${errors.join(" | ").slice(0, 500)}`,
      );
      const joined = replyTexts.join("\n");
      assert.ok(joined.includes(EXPECTED), `${label}: reply did not include ${EXPECTED}: ${joined.slice(0, 200)}`);
    }
    return {
      label,
      accountType: account.account.type,
      threadIdPrefix: threadId.slice(0, 8),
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
  const cli = await runCauseEffect(resolveCodexCli());
  const rust = await runScenario("rust", createCodexAppServerClient(cli.executable, 120_000));
  const report = {
    ok: true,
    providerRefused: rust.providerRefused,
    cliVersion: cli.version,
    executableIsChatGptApp: cli.executable.includes("ChatGPT.app"),
    rust,
  };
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
