import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const agentFoldersToolOps = nativeInlineAdapter("agent/agent-folders-tool", "openbot_native_agent_folders_tool_v1").api;

const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-folders-tool-native-e2e");

function libraryFile():
  | "openbot_agent_folders_tool.dll"
  | "libopenbot_agent_folders_tool.dylib"
  | "libopenbot_agent_folders_tool.so" {
  if (process.platform === "win32") return "openbot_agent_folders_tool.dll";
  if (process.platform === "darwin") return "libopenbot_agent_folders_tool.dylib";
  return "libopenbot_agent_folders_tool.so";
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
  check("reasons", () => {
    assert.strictEqual(agentFoldersToolOps.coverageReasonNative("already-added"), "The agent already has this folder.");
    assert.strictEqual(
      agentFoldersToolOps.coverageReasonNative("in-folder", "/work/shared/docs"),
      "It is in /work/shared/docs, which the agent already has.",
    );
    assert.strictEqual(agentFoldersToolOps.coverageReasonNative("bogus", "x"), undefined);
    assert.strictEqual(agentFoldersToolOps.refusalReasonNative("limit", 5), "An agent can have at most 5 folders.");
    assert.strictEqual(
      agentFoldersToolOps.refusalReasonNative("missing", 5),
      "No folder is at this path on the computer that runs OpenBot.",
    );
  });
  check("request-and-note", () => {
    assert.strictEqual(
      agentFoldersToolOps.requestRefusalNative({ requestedByPerson: true, requestersCanAdminister: false }),
      null,
    );
    assert.ok(
      agentFoldersToolOps
        .requestRefusalNative({ requestedByPerson: false, requestersCanAdminister: true })
        ?.startsWith("Only a person's message"),
    );
    assert.deepStrictEqual(agentFoldersToolOps.folderNoteNative({ outcome: "covered", path: "/a", reason: "r" }), {
      path: "/a",
      outcome: "covered",
      reason: "r",
    });
    assert.strictEqual(agentFoldersToolOps.folderNoteNative({ outcome: "ready", path: "/a", reason: "r" }), null);
  });
  check("grant-plan", () => {
    assert.deepStrictEqual(agentFoldersToolOps.grantFilteredNative(["/a", "/b", "/c"], ["/b"]), {
      added: ["/a", "/c"],
      replaced: [],
    });
    assert.strictEqual(
      agentFoldersToolOps.refusedMessageNative([
        { path: "/a", reason: "r1" },
        { path: "/b", reason: "r2" },
      ]),
      "Nothing changed. /a: r1 /b: r2 Remove these folders and retry.",
    );
    assert.deepStrictEqual(
      agentFoldersToolOps.readyPathsNative([
        { outcome: "ready", path: "/a" },
        { outcome: "covered", path: "/b" },
      ]),
      ["/a"],
    );
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_AGENT_FOLDERS_TOOL_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `agent folders tool library not found at ${libraryPath}`);

  directChecks();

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
