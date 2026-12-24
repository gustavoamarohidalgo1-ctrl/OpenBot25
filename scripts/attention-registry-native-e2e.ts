import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const OUT = resolve(import.meta.dirname, "../.openbot-build/attention-registry-native-e2e");

function libraryFile():
  | "openbot_attention_registry.dll"
  | "libopenbot_attention_registry.dylib"
  | "libopenbot_attention_registry.so" {
  if (process.platform === "win32") return "openbot_attention_registry.dll";
  if (process.platform === "darwin") return "libopenbot_attention_registry.dylib";
  return "libopenbot_attention_registry.so";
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
  check("pending-decisions", () => {
    assert.strictEqual(
      attentionRegistryOps.closesForUserMessageNative({
        pendingAgentId: "a1",
        agentId: "a1",
        pendingThreadId: "t1",
        publicThreadId: "t1",
        pendingTurnId: "u1",
        turnId: "u1",
        saving: false,
        detached: false,
        responseKind: "dynamic-tool",
      }),
      true,
    );
    assert.strictEqual(
      attentionRegistryOps.closesForUserMessageNative({
        pendingAgentId: "a1",
        agentId: "a1",
        pendingThreadId: "t1",
        publicThreadId: "t1",
        pendingTurnId: "u1",
        turnId: "u1",
        saving: false,
        detached: false,
        responseKind: "mcp-elicitation",
      }),
      false,
    );
    assert.strictEqual(attentionRegistryOps.outlivesTurnNative({ detachedPresent: false, subagent: true }), true);
    assert.strictEqual(
      attentionRegistryOps.plainBlockNative({
        vault: false,
        apiKey: false,
        location: false,
        autoPresent: false,
        anySecret: true,
      }),
      false,
    );
    assert.strictEqual(
      attentionRegistryOps.providerStopsCallNative({ detachPresent: false, answerBeforePresent: true }),
      true,
    );
  });
  check("answers-and-credits", () => {
    assert.strictEqual(attentionRegistryOps.answerViaNative(true), "remote");
    assert.strictEqual(attentionRegistryOps.answerViaNative(false), "local");
    assert.strictEqual(
      attentionRegistryOps.respondsAsAdminNative({ hasResponder: false, canAdminister: null, owner: false }),
      true,
    );
    assert.strictEqual(
      attentionRegistryOps.respondsAsAdminNative({ hasResponder: true, canAdminister: false, owner: true }),
      false,
    );
    assert.strictEqual(attentionRegistryOps.creditsSumNative([0.1, 0.2]), 0.3);
    assert.strictEqual(attentionRegistryOps.creditsSumNative([1.2345]), 1.235);
  });
  check("tool-answer-and-host", () => {
    const created = bridgeValue({ op: "attentionFlow.create" });
    assert.ok(isDynamicRecord(created));
    assert.deepEqual(
      bridgeValue({
        op: "attentionFlow.toolAnswer",
        instance: created.instance,
        decision: "accept",
        responder: {},
        choice: null,
      }),
      { decision: "accept", via: "remote" },
    );
    assert.strictEqual(attentionRegistryOps.httpsHostOkNative("https:", "Example.COM"), "example.com");
    assert.strictEqual(attentionRegistryOps.httpsHostOkNative("http:", "example.com"), null);
  });
  check("automatic-approval", () => {
    const created = bridgeValue({ op: "attentionFlow.create" });
    assert.ok(isDynamicRecord(created));
    const approves = (workspaceSandboxed: boolean, policyAllows: boolean) =>
      bridgeValue({ op: "attentionFlow.autoApprove", instance: created.instance, workspaceSandboxed, policyAllows });
    assert.deepEqual(
      [approves(true, true), approves(true, false), approves(false, true), approves(false, false)],
      [false, false, true, false],
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ATTENTION_REGISTRY_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `attention registry library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_ATTENTION_REGISTRY_DISABLED = "1";
  
  delete process.env.OPENBOT_ATTENTION_REGISTRY_DISABLED;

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
