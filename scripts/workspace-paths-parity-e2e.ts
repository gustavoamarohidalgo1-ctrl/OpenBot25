import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  isWithin,
  rebaseLegacyWorkspacePath,
  sharedPathFromInput,
  workspacePathFromInput,
} from "../src/backend/workspace-paths";

const OUT = resolve(import.meta.dirname, "../.openbot-build/workspace-paths-parity-e2e");
const SHARED_ROOT = "/data/shared";
const AGENT = "agent-123e4567-e89b-1234-5678-1234567890ab";
const LEGACY = "bot-123e4567-e89b-1234-5678-1234567890ab";
const UUID = "123e4567-e89b-4234-8678-1234567890ab";
const WORKSPACE_ROOT = `/home/u/OpenBot/Agents/${AGENT}`;

function libraryFile():
  | "openbot_workspace_paths.dll"
  | "libopenbot_workspace_paths.dylib"
  | "libopenbot_workspace_paths.so" {
  if (process.platform === "win32") return "openbot_workspace_paths.dll";
  if (process.platform === "darwin") return "libopenbot_workspace_paths.dylib";
  return "libopenbot_workspace_paths.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  process.env.OPENBOT_WORKSPACE_PATHS_DISABLED = "1";
  const expected = run();
  delete process.env.OPENBOT_WORKSPACE_PATHS_DISABLED;
  const native = run();
  process.env.OPENBOT_WORKSPACE_PATHS_DISABLED = "1";
  const fallback = run();
  delete process.env.OPENBOT_WORKSPACE_PATHS_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const SHARED_CASES: readonly string[] = [
  "~/OpenBot/Shared/reports/a.txt",
  "OpenBot/Shared/x.txt",
  "Shared/x.txt",
  "docs/../notes/a.txt",
  "/etc/passwd",
  "docs\\win\\a.txt",
  "Shared/",
  "Sharedx/a.txt",
  "",
  "./a/./b.txt",
  "a/b/../../c.txt",
];

const WORKSPACE_CASES: readonly string[] = [
  `~/OpenBot/Agents/${AGENT}/notes/a.txt`,
  `OpenBot/Agents/${AGENT}/x.txt`,
  `~/OpenBot/Bots/${LEGACY}/x.txt`,
  `OpenBot/Bots/${LEGACY}/x.txt`,
  "~/other/file.txt",
  "/abs/path.txt",
  "my%20file.txt",
  "%E0%A4%A",
  "  notes/a.txt  ",
  "notes\\win\\a.txt",
  "../outside.txt",
  "",
];

const REBASE_CASES: readonly { readonly name: string; readonly workspacePath: string; readonly candidate: string }[] = [
  {
    name: "rebase-agents-to-bots",
    workspacePath: WORKSPACE_ROOT,
    candidate: `/home/u/OpenBot/Bots/${LEGACY}/sub/f.txt`,
  },
  {
    name: "rebase-outside-counterpart",
    workspacePath: WORKSPACE_ROOT,
    candidate: "/home/u/OpenBot/Bots/other/f.txt",
  },
  {
    name: "rebase-counterpart-root-itself",
    workspacePath: WORKSPACE_ROOT,
    candidate: `/home/u/OpenBot/Bots/${LEGACY}`,
  },
  { name: "rebase-unrelated-workspace", workspacePath: "/srv/work/agent-x", candidate: "/srv/work/agent-x/f.txt" },
  {
    name: "rebase-bots-to-agents",
    workspacePath: `/home/u/OpenBot/Bots/${LEGACY}`,
    candidate: `/home/u/OpenBot/Agents/${AGENT}/a.txt`,
  },
];

const WITHIN_CASES: readonly { readonly name: string; readonly root: string; readonly candidate: string }[] = [
  { name: "within-child", root: "/a/b", candidate: "/a/b/c" },
  { name: "within-equal", root: "/a/b", candidate: "/a/b" },
  { name: "within-sibling-prefix", root: "/a/b", candidate: "/a/bc/d" },
  { name: "within-parent", root: "/a/b", candidate: "/a" },
  { name: "within-root-slash", root: "/", candidate: "/x" },
  { name: "within-dotdot-inside", root: "/a/b", candidate: "/a/b/../c" },
  { name: "within-trailing-slash-root", root: "/a/b/", candidate: "/a/b/c" },
  { name: "within-dotdot-escape", root: "/a/b", candidate: "/a/b/../../etc" },
];

function workspacePathFromInputOnWindows(root: string, written: string): string {
  const module = JSON.stringify(join(import.meta.dirname, "../src/backend/workspace-paths"));
  const code = `
    const { sharedPathFromInput, workspacePathFromInput } = await import(${module});
    sharedPathFromInput("/shared", "a");
    Object.defineProperty(process, "platform", { value: "win32" });
    process.stdout.write(workspacePathFromInput(...${JSON.stringify([root, AGENT, written])}));`;
  return execFileSync(process.execPath, ["-e", code], {
    encoding: "utf8",
    env: { ...process.env, HOME: "C:\\Users\\José" },
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_WORKSPACE_PATHS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `workspace paths library not found at ${libraryPath}`);

  for (const [index, written] of SHARED_CASES.entries()) {
    compare(`shared-${index}`, () => sharedPathFromInput(SHARED_ROOT, written));
  }
  for (const [index, written] of WORKSPACE_CASES.entries()) {
    compare(`workspace-${index}`, () => workspacePathFromInput(WORKSPACE_ROOT, AGENT, written));
  }
  for (const entry of REBASE_CASES) {
    compare(entry.name, () => rebaseLegacyWorkspacePath(entry.workspacePath, AGENT, entry.candidate));
  }
  for (const entry of WITHIN_CASES) {
    compare(entry.name, () => isWithin(entry.root, entry.candidate));
  }

  assert.equal(sharedPathFromInput(SHARED_ROOT, "Shared/x.txt"), "/data/shared/x.txt", "shared fixture");
  assert.equal(isWithin("/a/b", "/a/b/c"), true, "within fixture");
  assert.equal(isWithin("/a/b", "/a/b"), false, "within equal fixture");

  const hostPlatform = process.platform;
  Object.defineProperty(process, "platform", { value: "win32" });
  const root = `C:\\Users\\José\\OpenBot\\Agents\\${AGENT}`;
  const windows = {
    shared: sharedPathFromInput("C:\\Shared", "Shared\\ñ 😀\\..\\x.txt"),
    sharedAbsolute: sharedPathFromInput("C:\\Shared", "D:\\a\\b.txt"),
    workspace: ["notes/ñ.txt", "~/b.txt", "D:\\c.txt"].map((path) => workspacePathFromInputOnWindows(root, path)),
    rebased: rebaseLegacyWorkspacePath(`C:\\OpenBot\\Agents\\agent-${UUID}`, `agent-${UUID}`, `C:/OpenBot/Bots/bot-${UUID}/é/f.txt`),
    inside: isWithin("C:\\ws", "C:\\ws\\é.txt"),
    outside: ["C:\\ws", "C:\\ws2\\a", "C:\\ws\\..\\a", "D:\\ws\\a"].map((path) => isWithin("C:\\ws", path)),
  };
  assert.throws(() => isWithin("ws", "C:\\ws\\a"));
  Object.defineProperty(process, "platform", { value: hostPlatform });
  assert.deepEqual(windows, {
    shared: "C:\\Shared\\x.txt",
    sharedAbsolute: "D:\\a\\b.txt",
    workspace: [`${root}\\notes\\ñ.txt`, "C:\\Users\\José\\b.txt", "D:\\c.txt"],
    rebased: `C:\\OpenBot\\Agents\\agent-${UUID}\\é\\f.txt`,
    inside: true,
    outside: [false, false, false, false],
  });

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
