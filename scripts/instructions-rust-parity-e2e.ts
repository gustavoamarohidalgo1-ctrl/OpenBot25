import assert from "node:assert/strict";
import { chmod, mkdir, readFile, rm, stat, symlink, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Cause, Effect, Exit, Result } from "effect";
import {
  AgentInstructionsFileFailed,
  AgentInstructionsFileRefused,
  agentInstructionsRevealPath,
  missingInstructionFileNames,
  promptInstructionsFile,
  readAgentInstructionsFile,
  saveAgentInstructionsFile,
} from "../src/backend/agent/workspace-instructions";
import { resolveInstructionsDaemonBinary, stopInstructionsDaemon } from "../src/backend/instructions-daemon-client";

const OUT = resolve(import.meta.dirname, "../.openbot-build/instructions-rust-parity-e2e");

async function runEffect<A>(
  operation: Effect.Effect<A, AgentInstructionsFileFailed | AgentInstructionsFileRefused>,
): Promise<A> {
  const exit = await Effect.runPromiseExit(operation);
  if (Exit.isFailure(exit)) {
    const failure = Cause.findError(exit.cause);
    throw Result.isSuccess(failure) ? failure.success : Cause.squash(exit.cause);
  }
  return exit.value;
}

type ErrorDescription = { refused: string } | { failed: string } | { message: string };

type AttemptResult = { ok: unknown } | { error: ErrorDescription };

interface ReadOpsResult {
  read: AttemptResult;
  reveal: AttemptResult;
  missing: AttemptResult;
  promptAgents: AttemptResult;
  promptClaude: AttemptResult;
}

interface SaveOpsResult {
  save: AttemptResult;
  readAfter: AttemptResult;
  modeAfter: AttemptResult;
  contentAfter: AttemptResult;
}

interface MissingOpsResult {
  read: AttemptResult;
  missing: AttemptResult;
  save: AttemptResult;
}

type OpsResult = ReadOpsResult | SaveOpsResult | MissingOpsResult;

function describeError(error: unknown): ErrorDescription {
  if (error instanceof AgentInstructionsFileRefused) return { refused: error.reason };
  if (error instanceof AgentInstructionsFileFailed) return { failed: error.operation };
  return { message: error instanceof Error ? error.message : String(error) };
}

async function attempt<A>(run: () => Promise<A>): Promise<AttemptResult> {
  try {
    return { ok: await run() };
  } catch (error) {
    return { error: describeError(error) };
  }
}

function normalizeJson(value: OpsResult, ws: string): string {
  return (JSON.stringify(value) ?? "null").split(ws).join("<ws>");
}

async function withMode<A>(rust: boolean, run: () => Promise<A>): Promise<A> {
  if (rust) process.env.OPENBOT_INSTRUCTIONS_RUST = "1";
  else process.env.OPENBOT_INSTRUCTIONS_RUST = "0";
  try {
    return await run();
  } finally {
    delete process.env.OPENBOT_INSTRUCTIONS_RUST;
  }
}

async function readOps(ws: string): Promise<ReadOpsResult> {
  return {
    read: await attempt(() => runEffect(readAgentInstructionsFile(ws))),
    reveal: await attempt(() => runEffect(agentInstructionsRevealPath(ws))),
    missing: await attempt(() => runEffect(missingInstructionFileNames(ws))),
    promptAgents: await attempt(() => runEffect(promptInstructionsFile(ws, ["AGENTS.md"]))),
    promptClaude: await attempt(() => runEffect(promptInstructionsFile(ws, ["CLAUDE.md"]))),
  };
}

async function saveOps(ws: string, text: string, expected: string): Promise<SaveOpsResult> {
  return {
    save: await attempt(() => runEffect(saveAgentInstructionsFile(ws, text, expected))),
    readAfter: await attempt(() => runEffect(readAgentInstructionsFile(ws))),
    modeAfter: await attempt(async () => {
      const info = await stat(join(ws, "AGENTS.md"));
      return info.mode & 0o777;
    }),
    contentAfter: await attempt(async () => {
      const content = await readFile(join(ws, "AGENTS.md"), "utf8");
      return content.length > 80 ? `${content.slice(0, 80)}...(${content.length})` : content;
    }),
  };
}

interface Case {
  name: string;
  setup: (ws: string, outside: string) => Promise<void>;
  run: (ws: string) => Promise<OpsResult>;
}

const CASES: Case[] = [
  {
    name: "empty",
    setup: async () => {},
    run: readOps,
  },
  {
    name: "agents-file",
    setup: async (ws) => {
      await writeFile(join(ws, "AGENTS.md"), "Hello\nworld\n");
      await chmod(join(ws, "AGENTS.md"), 0o644);
    },
    run: readOps,
  },
  {
    name: "claude-only",
    setup: async (ws) => {
      await writeFile(join(ws, "CLAUDE.md"), "Claude text");
    },
    run: readOps,
  },
  {
    name: "symlink-outside",
    setup: async (ws, outside) => {
      await writeFile(outside, "secret outside");
      await symlink(outside, join(ws, "AGENTS.md"));
    },
    run: readOps,
  },
  {
    name: "symlink-inside",
    setup: async (ws) => {
      await writeFile(join(ws, "inner.txt"), "inner text");
      await symlink(join(ws, "inner.txt"), join(ws, "AGENTS.md"));
    },
    run: readOps,
  },
  {
    name: "broken-symlink",
    setup: async (ws) => {
      await symlink(join(ws, "no-such-target.txt"), join(ws, "AGENTS.md"));
    },
    run: readOps,
  },
  {
    name: "directory-named-agents",
    setup: async (ws) => {
      await mkdir(join(ws, "AGENTS.md"));
    },
    run: readOps,
  },
  {
    name: "claude-symlink-to-agents",
    setup: async (ws) => {
      await writeFile(join(ws, "AGENTS.md"), "agents body");
      await symlink(join(ws, "AGENTS.md"), join(ws, "CLAUDE.md"));
    },
    run: readOps,
  },
  {
    name: "large-file",
    setup: async (ws) => {
      await writeFile(join(ws, "AGENTS.md"), "a".repeat(300_000));
    },
    run: readOps,
  },
  {
    name: "prompt-trim-and-truncate",
    setup: async (ws) => {
      await writeFile(join(ws, "AGENTS.md"), `  ${"b".repeat(40_000)}  `);
    },
    run: readOps,
  },
  {
    name: "non-utf8",
    setup: async (ws) => {
      await writeFile(join(ws, "AGENTS.md"), Buffer.from([0xff, 0xfe, 0x61, 0x80, 0x62, 0xc3, 0x28]));
    },
    run: readOps,
  },
  {
    name: "save-new",
    setup: async () => {},
    run: (ws) => saveOps(ws, "Saved text\n", ""),
  },
  {
    name: "save-existing-preserve-mode",
    setup: async (ws) => {
      await writeFile(join(ws, "AGENTS.md"), "old");
      await chmod(join(ws, "AGENTS.md"), 0o644);
    },
    run: (ws) => saveOps(ws, "new body", "old"),
  },
  {
    name: "save-changed",
    setup: async (ws) => {
      await writeFile(join(ws, "AGENTS.md"), "current");
    },
    run: (ws) => saveOps(ws, "replacement", "wrong expected"),
  },
];

async function runCase(testCase: Case): Promise<void> {
  const sides = ["ts", "rust"] as const;
  const results: { ts: string; rust: string } = { ts: "", rust: "" };
  for (const side of sides) {
    const ws = join(OUT, `${testCase.name}-${side}`);
    const outside = join(OUT, `${testCase.name}-outside-${side}.txt`);
    await rm(ws, { recursive: true, force: true });
    await rm(outside, { force: true });
    await mkdir(ws, { recursive: true });
    await testCase.setup(ws, outside);
    const output = await withMode(side === "rust", () => testCase.run(ws));
    results[side] = normalizeJson(output, ws);
  }
  assert.equal(results.rust, results.ts, `case ${testCase.name} differs between TS and Rust`);
}

async function runMissingWorkspaceCase(): Promise<void> {
  const results: { ts: string; rust: string } = { ts: "", rust: "" };
  for (const side of ["ts", "rust"] as const) {
    const ws = join(OUT, `missing-ws-${side}`);
    const output: MissingOpsResult = await withMode(side === "rust", async () => ({
      read: await attempt(() => runEffect(readAgentInstructionsFile(ws))),
      missing: await attempt(() => runEffect(missingInstructionFileNames(ws))),
      save: await attempt(() => runEffect(saveAgentInstructionsFile(ws, "x", ""))),
    }));
    results[side] = normalizeJson(output, ws);
  }
  assert.equal(results.rust, results.ts, "missing workspace case differs between TS and Rust");
}

async function runHalfEmojiCase(): Promise<void> {
  const ws = join(OUT, "half-emoji");
  await rm(ws, { recursive: true, force: true });
  await mkdir(ws, { recursive: true });
  await runEffect(saveAgentInstructionsFile(ws, "half \ud83d of \u{1F600}", ""));
  assert.equal(await readFile(join(ws, "AGENTS.md"), "utf8"), "half \ufffd of \u{1F600}");
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  if (process.platform === "win32") {
    const report = { ok: true, skipped: "win32 needs a separate symlink and mode check" };
    await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(report)}\n`);
    return;
  }
  const binary = resolveInstructionsDaemonBinary();
  assert.ok(
    binary,
    "openbot-instructions binary not found; run cargo build --release --manifest-path native/openbot-instructions/Cargo.toml",
  );
  process.env.OPENBOT_INSTRUCTIONS_DAEMON_PATH = binary;
  for (const testCase of CASES) {
    await runCase(testCase);
  }
  await runMissingWorkspaceCase();
  await runHalfEmojiCase();
  const report = { ok: true, binary, cases: CASES.map((testCase) => testCase.name), scenariosEqual: true };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, scenariosEqual: true, cases: report.cases })}\n`);
  stopInstructionsDaemon();
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? (cause.stack ?? cause.message) : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
