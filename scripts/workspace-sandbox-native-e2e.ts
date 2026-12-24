import { mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { ThreadLifecycle } from "../src/backend/agent/thread-lifecycle";
import type { ThreadLifecycleOptions } from "../src/backend/agent/thread-lifecycle-types";
import {
  agentWriteAreas,
  codexSandboxMode,
  confinedWritesAllowed,
  effectiveAgentFolders,
  existingAgentFolders,
  setChannelFolderSource,
  unwritableAgentFolders,
  workspaceExcludedFolders,
  workspaceTemporaryPaths,
  workspaceWritableRoots,
} from "../src/backend/agent/workspace-sandbox";
import { bridgeValue } from "../src/backend/rust-backend";

type SandboxAgent = Pick<
  AgentSummary,
  "id" | "access" | "additionalFolders" | "excludedFolders" | "provider" | "workspacePath"
>;

function sandboxAgent(overrides: Partial<SandboxAgent>): SandboxAgent {
  return {
    id: "agent-1",
    access: "workspace",
    provider: "codex",
    workspacePath: "/work/agent-1",
    ...overrides,
  };
}

function lifecycleWith(asksFirst: boolean): ThreadLifecycle {
  const options: unknown = {
    store: { database: { userDataPath: "/data" }, sharedRoot: "/shared", list: () => [], agentDefaults: () => ({}) },
    hooks: { logReleaseFailure: () => undefined },
    asksFirst: () => asksFirst,
  };
  return new ThreadLifecycle(options as ThreadLifecycleOptions);
}

const approval = (access: "full" | "workspace", asksFirst: boolean) =>
  lifecycleWith(asksFirst).approvalPolicy({ id: "agent-1", access });

const confined = (access: "full" | "workspace", excludedFolders: string[], paths: readonly string[]) =>
  confinedWritesAllowed(sandboxAgent({ access, workspacePath: "/ws", excludedFolders }), "/shared", paths);

const checkedFolders = ["/a", "/missing", "/d", "/locked", "/extra"];
bridgeValue({
  op: "agentPromptLogic.x14",
  folders: checkedFolders,
  found: checkedFolders.map((path) => path !== "/missing"),
  writable: checkedFolders.map((path) => path !== "/locked"),
  isLinux: true,
});
setChannelFolderSource((agentId) => (agentId === "member" ? ["/b", "/c"] : []));

const outDir = join(import.meta.dir, "..", ".openbot-build", "workspace-sandbox-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const cases: readonly Case[] = [
  {
    name: "sandbox-mode-workspace",
    run: () => codexSandboxMode(sandboxAgent({})),
    expected: "workspace-write",
  },
  {
    name: "sandbox-mode-full-access",
    run: () => codexSandboxMode(sandboxAgent({ access: "full" })),
    expected: "danger-full-access",
  },
  {
    name: "approval-asks-first",
    run: () => approval("full", true),
    expected: "untrusted",
  },
  {
    name: "approval-enforced",
    run: () => approval("workspace", true),
    expected: "on-request",
  },
  {
    name: "approval-no-ask",
    run: () => approval("full", false),
    expected: "on-request",
  },
  {
    name: "excluded-enforced",
    run: () => workspaceExcludedFolders({ access: "workspace", excludedFolders: ["/x/y"] }),
    expected: ["/x/y"],
  },
  {
    name: "excluded-not-enforced",
    run: () => workspaceExcludedFolders({ access: "full", excludedFolders: ["/x/y"] }),
    expected: [],
  },
  {
    name: "temp-paths-current",
    run: () => workspaceTemporaryPaths(),
    expected: process.platform === "win32" ? [tmpdir()] : [...new Set(["/tmp", tmpdir()])],
  },
  {
    name: "temp-paths-win32",
    run: () => workspaceTemporaryPaths("win32"),
    expected: [tmpdir()],
  },
  {
    name: "temp-paths-linux",
    run: () => workspaceTemporaryPaths("linux"),
    expected: ["/tmp", tmpdir()],
  },
  {
    name: "write-areas",
    run: () => agentWriteAreas(
        [
          sandboxAgent({ id: "a1", workspacePath: "/work/a1", additionalFolders: ["/extra1"] }),
          sandboxAgent({ id: "a2", access: "full", workspacePath: "/work/a2" }),
        ],
        "/shared",
      ),
    expected: ["/shared", "/tmp", tmpdir(), "/work/a1", "/extra1"],
  },
  {
    name: "effective-folders",
    run: () => effectiveAgentFolders(sandboxAgent({ id: "member", additionalFolders: ["/a", "/b"] })),
    expected: ["/a", "/b", "/c"],
  },
  {
    name: "existing-folders",
    run: () => existingAgentFolders(sandboxAgent({ additionalFolders: ["/a", "/missing", "/d"] })),
    expected: ["/a", "/d"],
  },
  {
    name: "unwritable-folders",
    run: () => unwritableAgentFolders(sandboxAgent({ additionalFolders: ["/a", "/locked"] })),
    expected: ["/locked"],
  },
  {
    name: "writable-roots",
    run: () => workspaceWritableRoots(sandboxAgent({ workspacePath: "/ws", additionalFolders: ["/extra"] }), "/shared"),
    expected: ["/ws", "/shared", "/extra"],
  },
  {
    name: "confined-writes-in-roots",
    run: () => confined("workspace", [], ["/ws/a.txt"]),
    expected: true,
  },
  {
    name: "confined-writes-in-excluded",
    run: () => confined("workspace", ["/ws/private"], ["/ws/private/a.txt"]),
    expected: false,
  },
  {
    name: "confined-writes-parent-steps",
    run: () => confined("workspace", [], ["/ws/b/../../c"]),
    expected: false,
  },
  {
    name: "confined-writes-relative-path",
    run: () => confined("workspace", [], ["a.txt"]),
    expected: false,
  },
  {
    name: "confined-writes-full-access",
    run: () => confined("full", [], []),
    expected: false,
  },
];

const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: isDeepStrictEqual(actual, expected), actual };
});

const failed = results.filter((entry) => !entry.pass);
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) throw new Error(`Cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
