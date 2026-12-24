import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { directPageLimit, directThreadId } from "../src/backend/team-chat-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/team-chat-parity-e2e");

function libraryFile():
  | "openbot_team_chat_store.dll"
  | "libopenbot_team_chat_store.dylib"
  | "libopenbot_team_chat_store.so" {
  if (process.platform === "win32") return "openbot_team_chat_store.dll";
  if (process.platform === "darwin") return "libopenbot_team_chat_store.dylib";
  return "libopenbot_team_chat_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

type Outcome = { readonly ok: true; readonly value: unknown } | { readonly ok: false; readonly error: string };

function attempt(run: () => unknown): Outcome {
  try {
    return { ok: true, value: run() };
  } catch (cause) {
    return { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function compare(name: string, run: () => unknown): void {
  process.env.OPENBOT_TEAM_CHAT_STORE_DISABLED = "1";
  const expected = attempt(run);
  delete process.env.OPENBOT_TEAM_CHAT_STORE_DISABLED;
  const native = attempt(run);
  process.env.OPENBOT_TEAM_CHAT_STORE_DISABLED = "1";
  const fallback = attempt(run);
  delete process.env.OPENBOT_TEAM_CHAT_STORE_DISABLED;
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const THREAD_CASES: readonly { readonly name: string; readonly left: string; readonly right: string }[] = [
  { name: "thread-basic", left: "user-b", right: "user-a" },
  { name: "thread-basic-reversed", left: "user-a", right: "user-b" },
  { name: "thread-same", left: "same", right: "same" },
  { name: "thread-empty-left", left: "", right: "user-a" },
  { name: "thread-unicode-gate", left: "café", right: "user-a" },
  { name: "thread-mixed-case", left: "User-B", right: "user-a" },
];

const LIMIT_CASES: readonly { readonly name: string; readonly value: number }[] = [
  { name: "limit-one", value: 1 },
  { name: "limit-hundred", value: 100 },
  { name: "limit-over-hundred", value: 101 },
  { name: "limit-large", value: 10_000 },
  { name: "limit-zero", value: 0 },
  { name: "limit-negative", value: -5 },
  { name: "limit-fraction", value: 1.5 },
  { name: "limit-nan", value: Number.NaN },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_TEAM_CHAT_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `team chat store library not found at ${libraryPath}`);

  for (const entry of THREAD_CASES) {
    compare(entry.name, () => directThreadId(entry.left, entry.right));
  }
  for (const entry of LIMIT_CASES) {
    compare(entry.name, () => directPageLimit(entry.value));
  }

  const expectedThread = `dm-${createHash("sha256").update("user-a\u0000user-b").digest("hex").slice(0, 32)}`;
  assert.equal(directThreadId("user-b", "user-a"), expectedThread, "thread fixture");
  assert.equal(directThreadId("user-a", "user-b"), expectedThread, "thread symmetry fixture");
  assert.equal(directPageLimit(250), 100, "limit fixture");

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
