import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { AGENT_PROVIDERS } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { prepareBindProviderSession } from "../src/backend/database/provider-sessions";
import { nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("database/provider-session-store");
const decodeSessionRowNative = (record: unknown) =>
  callNative.decode("decodeSessionRowNative", { op: "decodeSessionRow", record, providers: AGENT_PROVIDERS });
const toProviderSessionNative = (row: object) => callNative({ op: "toProviderSession", row })?.value;

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-session-store-native-e2e");

function libraryFile():
  | "openbot_provider_session_store.dll"
  | "libopenbot_provider_session_store.dylib"
  | "libopenbot_provider_session_store.so" {
  if (process.platform === "win32") return "openbot_provider_session_store.dll";
  if (process.platform === "darwin") return "libopenbot_provider_session_store.dylib";
  return "libopenbot_provider_session_store.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const ROW: DynamicRecord = {
  id: "sess-1",
  thread_id: "thread-1",
  provider: "codex",
  external_session_id: "ext-1",
  model: "gpt-5",
  effort: "medium",
  state: "active",
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T01:00:00.000Z",
  resume_cursor: "cursor-1",
};

interface NormalizedBind {
  readonly commandId: string;
  readonly session: {
    readonly threadId: string;
    readonly provider: string;
    readonly externalSessionId: string;
    readonly model: string;
    readonly effort: string;
    readonly state: string;
    readonly resumeCursor: string | null;
    readonly idIsUuid: boolean;
    readonly createdAtIsUpdatedAt: boolean;
    readonly nowMatches: boolean;
  };
}

function normalizedBind(): NormalizedBind {
  const prepared = prepareBindProviderSession({
    threadId: "thread-1",
    provider: "claude",
    externalSessionId: "ext-9",
    model: "opus",
    effort: "high",
  });
  return {
    commandId: prepared.commandId,
    session: {
      threadId: prepared.session.threadId,
      provider: prepared.session.provider,
      externalSessionId: prepared.session.externalSessionId,
      model: prepared.session.model,
      effort: prepared.session.effort,
      state: prepared.session.state,
      resumeCursor: prepared.session.resumeCursor,
      idIsUuid: /^[0-9a-f-]{36}$/u.test(prepared.session.id),
      createdAtIsUpdatedAt: prepared.session.createdAt === prepared.session.updatedAt,
      nowMatches: prepared.now === prepared.session.createdAt,
    },
  };
}

function bindChecks(): void {
  let pass = true;
  try {
    assert.deepStrictEqual(normalizedBind(), {
      commandId: "provider-session:bind:thread-1:claude:ext-9",
      session: {
        threadId: "thread-1",
        provider: "claude",
        externalSessionId: "ext-9",
        model: "opus",
        effort: "high",
        state: "active",
        resumeCursor: "ext-9",
        idIsUuid: true,
        createdAtIsUpdatedAt: true,
        nowMatches: true,
      },
    });
    const prepared = prepareBindProviderSession({
      threadId: "thread-9",
      provider: "pi",
      externalSessionId: "ext-9",
      model: "m1",
      effort: "low",
      resumeCursor: null,
    });
    assert.strictEqual(prepared.commandId, "provider-session:bind:thread-9:pi:ext-9");
    assert.strictEqual(prepared.session.resumeCursor, "ext-9");
    assert.strictEqual(prepared.session.state, "active");
  } catch {
    pass = false;
  }
  results.push({ name: "prepare-bind-structure", pass });
}

function directChecks(): void {
  let pass = true;
  try {
    assert.deepStrictEqual(decodeSessionRowNative(ROW), ROW);
    assert.strictEqual(decodeSessionRowNative(null), null);
    assert.strictEqual(decodeSessionRowNative("junk"), null);
    assert.strictEqual(decodeSessionRowNative({ ...ROW, provider: "nope" }), undefined);
    assert.strictEqual(decodeSessionRowNative({ ...ROW, state: "weird" }), undefined);
    const missingProvider: DynamicRecord = {
      id: "sess-1",
      thread_id: "thread-1",
      external_session_id: "ext-1",
      model: "gpt-5",
      effort: "medium",
      state: "active",
      created_at: "2026-01-01T00:00:00.000Z",
      updated_at: "2026-01-01T01:00:00.000Z",
      resume_cursor: "cursor-1",
    };
    assert.strictEqual(decodeSessionRowNative(missingProvider), undefined);
    const rowFields = {
      id: "sess-1",
      thread_id: "thread-1",
      provider: "codex",
      external_session_id: "ext-1",
      model: "gpt-5",
      effort: "medium",
      state: "active",
      created_at: "2026-01-01T00:00:00.000Z",
      updated_at: "2026-01-01T01:00:00.000Z",
      resume_cursor: "cursor-1",
    };
    assert.deepStrictEqual(toProviderSessionNative(rowFields), {
      id: "sess-1",
      threadId: "thread-1",
      provider: "codex",
      externalSessionId: "ext-1",
      model: "gpt-5",
      effort: "medium",
      state: "active",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T01:00:00.000Z",
      resumeCursor: "cursor-1",
    });
  } catch {
    pass = false;
  }
  process.env.OPENBOT_PROVIDER_SESSION_STORE_DISABLED = "1";
  const disabledUndefined = decodeSessionRowNative(ROW) === undefined;
  delete process.env.OPENBOT_PROVIDER_SESSION_STORE_DISABLED;
  results.push({ name: "direct-decoder-checks", pass: pass && disabledUndefined });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_PROVIDER_SESSION_STORE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `provider session store library not found at ${libraryPath}`);

  bindChecks();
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
