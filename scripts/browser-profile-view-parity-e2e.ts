import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { agentBrowserProfileView } from "../src/backend/agent/browser-profile-tool";

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-profile-view-parity-e2e");

function libraryFile():
  | "openbot_browser_profiles.dll"
  | "libopenbot_browser_profiles.dylib"
  | "libopenbot_browser_profiles.so" {
  if (process.platform === "win32") return "openbot_browser_profiles.dll";
  if (process.platform === "darwin") return "libopenbot_browser_profiles.dylib";
  return "libopenbot_browser_profiles.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  process.env.OPENBOT_BROWSER_PROFILES_DISABLED = "1";
  const expected = run();
  delete process.env.OPENBOT_BROWSER_PROFILES_DISABLED;
  const native = run();
  process.env.OPENBOT_BROWSER_PROFILES_DISABLED = "1";
  const fallback = run();
  delete process.env.OPENBOT_BROWSER_PROFILES_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

function agent(overrides: Partial<AgentSummary> = {}): AgentSummary {
  return {
    id: "agent-1",
    name: "Agent One",
    title: "Helper",
    description: "Does things",
    notifications: true,
    provider: "codex",
    model: "gpt-test",
    reasoningEffort: "medium",
    threadId: "thread-1",
    workspacePath: "/home/u/OpenBot/Agents/agent-1",
    preview: "",
    updatedAt: null,
    avatarSeed: "seed",
    avatarHue: 215,
    avatarUrl: null,
    ...overrides,
  };
}

const CASES: readonly {
  readonly name: string;
  readonly agent: AgentSummary;
  readonly profiles: readonly { readonly id: string; readonly name: string }[];
}[] = [
  { name: "view-shared", agent: agent(), profiles: [] },
  { name: "view-own", agent: agent({ ownBrowserSession: true }), profiles: [] },
  { name: "view-own-false-shared", agent: agent({ ownBrowserSession: false }), profiles: [] },
  {
    name: "view-named-found",
    agent: agent({ browserProfileId: "p1" }),
    profiles: [{ id: "p1", name: "Work" }],
  },
  { name: "view-named-deleted", agent: agent({ browserProfileId: "p1" }), profiles: [] },
  {
    name: "view-profile-wins-over-own",
    agent: agent({ ownBrowserSession: true, browserProfileId: "p1" }),
    profiles: [{ id: "p1", name: "Work" }],
  },
  {
    name: "view-empty-string-profile-id",
    agent: agent({ browserProfileId: "" }),
    profiles: [{ id: "", name: "Empty" }],
  },
  {
    name: "view-duplicate-profile-ids-first-wins",
    agent: agent({ browserProfileId: "p1" }),
    profiles: [
      { id: "p1", name: "First" },
      { id: "p1", name: "Second" },
    ],
  },
  {
    name: "view-unicode-name-gate",
    agent: agent({ browserProfileId: "p1" }),
    profiles: [{ id: "p1", name: "Café Profile" }],
  },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_PROFILES_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser profiles library not found at ${libraryPath}`);

  for (const entry of CASES) {
    compare(entry.name, () => agentBrowserProfileView(entry.agent, entry.profiles));
  }

  assert.deepEqual(agentBrowserProfileView(agent(), []), { kind: "shared" }, "shared fixture");
  assert.deepEqual(
    agentBrowserProfileView(agent({ browserProfileId: "p1" }), [{ id: "p1", name: "Work" }]),
    { kind: "named", name: "Work" },
    "named fixture",
  );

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
