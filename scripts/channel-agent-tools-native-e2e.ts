import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const channelAgentToolsOps = nativeAdapter("agent/channel-agent-tools").api;

const OUT = resolve(import.meta.dirname, "../.openbot-build/channel-agent-tools-native-e2e");

function libraryFile():
  | "openbot_channel_agent_tools.dll"
  | "libopenbot_channel_agent_tools.dylib"
  | "libopenbot_channel_agent_tools.so" {
  if (process.platform === "win32") return "openbot_channel_agent_tools.dll";
  if (process.platform === "darwin") return "libopenbot_channel_agent_tools.dylib";
  return "libopenbot_channel_agent_tools.so";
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

function expectedChannelId(key: string): string {
  const hex = createHash("sha256").update(`create_channel:${key}`).digest("hex");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-8${hex.slice(13, 16)}-a${hex.slice(17, 20)}-${hex.slice(20, 32)}`;
}

function directChecks(): void {
  check("channel-id", () => {
    assert.strictEqual(channelAgentToolsOps.createdChannelIdNative("key-1"), expectedChannelId("key-1"));
  });
  check("members", () => {
    assert.deepStrictEqual(
      channelAgentToolsOps.updatedMembersNative({
        storedMembers: ["a1", "a2", "a3"],
        removed: ["a2"],
        added: ["a4", "a1", "a2"],
      }),
      { members: ["a1", "a3", "a4"], added: ["a4"] },
    );
    assert.strictEqual(channelAgentToolsOps.memberCountExceededNative(6, 5), true);
    assert.strictEqual(channelAgentToolsOps.memberCountExceededNative(5, 5), false);
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_CHANNEL_AGENT_TOOLS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `channel agent tools library not found at ${libraryPath}`);

  directChecks();

  process.env.OPENBOT_CHANNEL_AGENT_TOOLS_DISABLED = "1";
  
  delete process.env.OPENBOT_CHANNEL_AGENT_TOOLS_DISABLED;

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
