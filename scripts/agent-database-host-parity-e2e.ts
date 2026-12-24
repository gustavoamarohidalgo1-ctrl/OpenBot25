import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import {
  AGENT_DATABASE_LIMITS,
  type AgentDatabaseHostMessage,
  type AgentDatabaseRequest,
} from "../src/backend/agent-data/agent-database-protocol";

const OUT = resolve(import.meta.dirname, "../.openbot-build/agent-database-host-parity-e2e");
const JS_HOST = resolve(import.meta.dirname, "../src/backend/agent-data/agent-database-host.ts");
const RUST_HOST = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-agent-data.exe" : "openbot-agent-data",
);

type Answer = Extract<AgentDatabaseHostMessage, { id: number }>;

function isAnswer(value: unknown): value is Answer {
  return isDynamicRecord(value) && typeof value.id === "number" && typeof value.ok === "boolean";
}

class HostClient {
  readonly #child: ReturnType<typeof spawn>;
  readonly #pending = new Map<number, (answer: Answer) => void>();

  constructor(command: string, args: string[]) {
    this.#child = spawn(command, args, { stdio: ["pipe", "pipe", "inherit"] });
    const stdout = this.#child.stdout;
    if (!stdout) throw new Error("The host has no output.");
    createInterface({ input: stdout }).on("line", (line) => {
      let parsed: unknown;
      try {
        parsed = JSON.parse(line);
      } catch {
        return;
      }
      if (!isAnswer(parsed)) return;
      const pending = this.#pending.get(parsed.id);
      this.#pending.delete(parsed.id);
      pending?.(parsed);
    });
  }

  send(request: AgentDatabaseRequest): Promise<Answer> {
    return new Promise((settle) => {
      this.#pending.set(request.id, settle);
      this.#child.stdin?.write(`${JSON.stringify(request)}\n`);
    });
  }

  stop(): void {
    this.#child.stdin?.end();
    this.#child.kill();
  }
}

async function runHost(command: string, args: string[], requests: readonly AgentDatabaseRequest[]): Promise<Answer[]> {
  const host = new HostClient(command, args);
  try {
    const answers: Answer[] = [];
    for (const request of requests) answers.push(await host.send(request));
    return answers;
  } finally {
    host.stop();
  }
}

const root = await mkdtemp(join(tmpdir(), "openbot-agent-data-parity-"));
mkdirSync(OUT, { recursive: true });

if (!existsSync(RUST_HOST)) {
  const built = spawnSync(
    "cargo",
    [
      "build",
      "--release",
      "--manifest-path",
      resolve(import.meta.dirname, "../native/Cargo.toml"),
      "-p",
      "openbot-agent-data",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The agent data host did not build.");
}

function requests(databasePath: string): AgentDatabaseRequest[] {
  const base = { databasePath, limits: AGENT_DATABASE_LIMITS, provision: true, protectedTables: [] };
  return [
    {
      kind: "statement",
      id: 1,
      ...base,
      mode: "write",
      sql: "CREATE TABLE owner_a (id INTEGER PRIMARY KEY, label TEXT)",
      parameters: [],
    },
    {
      kind: "statement",
      id: 2,
      ...base,
      mode: "write",
      sql: "CREATE TABLE owner_b (id INTEGER PRIMARY KEY, label TEXT)",
      parameters: [],
    },
    {
      kind: "statement",
      id: 3,
      ...base,
      mode: "write",
      sql: "INSERT INTO owner_a (label) VALUES (?)",
      parameters: ["first"],
    },
    {
      kind: "statement",
      id: 4,
      ...base,
      mode: "write",
      sql: "INSERT INTO owner_a (label) VALUES ('second')",
      parameters: [],
    },
    {
      kind: "statement",
      id: 5,
      ...base,
      mode: "write",
      sql: "INSERT INTO owner_a (label) VALUES (x'0102')",
      parameters: [],
    },
    {
      kind: "statement",
      id: 6,
      ...base,
      mode: "read",
      sql: "SELECT id, label, NULL AS empty_value FROM owner_a ORDER BY id",
      parameters: [],
    },
    {
      kind: "statement",
      id: 7,
      ...base,
      mode: "write",
      sql: "CREATE TABLE openbot_metadata (table_name TEXT PRIMARY KEY, owner_agent_id TEXT NOT NULL, created_at TEXT NOT NULL)",
      parameters: [],
    },
    {
      kind: "statement",
      id: 8,
      ...base,
      mode: "write",
      sql: "INSERT INTO openbot_metadata (table_name, owner_agent_id, created_at) VALUES ('owner_a', 'agent-1', '2026-01-01')",
      parameters: [],
    },
    {
      kind: "statement",
      id: 9,
      ...base,
      provision: false,
      mode: "write",
      sql: "INSERT INTO openbot_metadata (table_name, owner_agent_id, created_at) VALUES ('x', 'y', 'z')",
      parameters: [],
    },
    {
      kind: "statement",
      id: 10,
      ...base,
      provision: false,
      protectedTables: ["owner_b"],
      mode: "write",
      sql: "DROP TABLE owner_b",
      parameters: [],
    },
    {
      kind: "statement",
      id: 11,
      ...base,
      provision: false,
      protectedTables: [],
      mode: "write",
      sql: "DROP TABLE owner_a",
      parameters: [],
    },
    { kind: "statement", id: 12, ...base, mode: "read", sql: "ATTACH DATABASE 'other.db' AS other", parameters: [] },
    { kind: "statement", id: 13, ...base, mode: "read", sql: "PRAGMA page_size", parameters: [] },
    { kind: "statement", id: 14, ...base, mode: "read", sql: "PRAGMA journal_mode", parameters: [] },
    { kind: "statement", id: 15, ...base, mode: "read", sql: "SELECT load_extension('x')", parameters: [] },
    { kind: "statement", id: 16, ...base, mode: "read", sql: "SELECT * FROM owner_a", parameters: [] },
    { kind: "statement", id: 17, ...base, mode: "read", sql: "SELECT missing FROM nowhere", parameters: [] },
    { kind: "integrity-check", id: 18, databasePath },
    { kind: "close", id: 19, databasePath },
  ];
}

const jsPath = join(root, "js", "agent-data.db");
const rustPath = join(root, "rust", "agent-data.db");
mkdirSync(join(root, "js"), { recursive: true });
mkdirSync(join(root, "rust"), { recursive: true });

const jsAnswers = await runHost(process.execPath, [JS_HOST], requests(jsPath));
const rustAnswers = await runHost(RUST_HOST, [], requests(rustPath));

const results = jsAnswers.map((answer, index) => {
  const other = rustAnswers[index];
  assert.deepEqual(other, answer, `request ${index + 1} differs`);
  return { id: answer.id, ok: answer.ok, kind: answer.ok ? "result" : answer.failure.kind };
});

const report = { passed: true, requests: results.length, results };
writeFileSync(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
