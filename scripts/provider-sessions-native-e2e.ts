import assert from "node:assert/strict";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Effect } from "effect";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import {
  type PreparedBindProviderSession,
  type ProviderSession,
  prepareBindProviderSession,
} from "../src/backend/database/provider-sessions";
import { databaseRequest } from "../src/backend/native-process-reply";

type Source = { databasePath: string; nativePath: string };
const runSessions = <T,>(source: Source, operation: string, fields: object) =>
  databaseRequest(source, "provider sessions", { operation, ...fields }, (result: T) => result);
const bindPreparedProviderSessionInNativeProcess = (source: Source, prepared: PreparedBindProviderSession) =>
  runSessions<ProviderSession>(source, "bindProviderSession", prepared);
const deactivateProviderSessionsInNativeProcess = (source: Source, threadId: string) =>
  runSessions<unknown>(source, "deactivateProviderSessions", { threadId });
const updateProviderSessionConfigInNativeProcess = (
  source: Source,
  sessionId: string,
  threadId: string,
  model: string,
  effort: string,
  commandId: string,
) =>
  runSessions<unknown>(source, "updateProviderSessionConfig", { sessionId, threadId, model, effort, commandId });

const output = resolve(import.meta.dirname, "../.openbot-build/provider-sessions-native-e2e");
await mkdir(output, { recursive: true });
const root = await mkdtemp(join(output, "synthetic-"));
const threadId = "openbot-thread-chief";
const database = new OpenBotDatabase(root);
const source = {
  databasePath: database.path,
  nativePath: resolve(
    import.meta.dirname,
    "../native/target/release",
    process.platform === "win32" ? "openbot-provider-sessions.exe" : "openbot-provider-sessions",
  ),
};
const first = prepareBindProviderSession({
  threadId,
  provider: "codex",
  externalSessionId: "first-session",
  model: "model-one",
  effort: "medium",
});
const second = prepareBindProviderSession({
  threadId,
  provider: "claude",
  externalSessionId: "second-session",
  model: "model-two",
  effort: "low",
});

try {
  await Effect.runPromise(database.initialize());
  database.replaceAgents(
    "import-chief",
    [
      {
        id: "chief",
        name: "Chief",
        title: "Coordinator",
        description: "",
        notifications: true,
        provider: "codex",
        model: "model-one",
        reasoningEffort: "medium",
        threadId,
        workspacePath: root,
        preview: "",
        updatedAt: first.now,
        avatarSeed: "chief",
        avatarHue: null,
        avatarUrl: null,
      },
    ],
    "agents.imported",
  );
  const original = await Effect.runPromise(bindPreparedProviderSessionInNativeProcess(source, first));
  assert.equal(database.activeProviderSession(threadId, "codex")?.id, original.id);
  assert.throws(
    () => database.bindProviderSession({ ...first.session, provider: JSON.parse('"gemini"') }),
    new Error("Unknown provider for a provider session."),
  );
  assert.equal(database.listProviderSessions(threadId).length, 1);
  const replacement = await Effect.runPromise(bindPreparedProviderSessionInNativeProcess(source, second));
  assert.equal(database.activeProviderSession(threadId, "codex"), null);
  await Effect.runPromise(
    updateProviderSessionConfigInNativeProcess(source, replacement.id, threadId, "model-three", "high", "update-model"),
  );
} finally {
  database.close();
}

const reopened = new OpenBotDatabase(root);
try {
  await Effect.runPromise(reopened.initialize());
  const retry = await Effect.runPromise(bindPreparedProviderSessionInNativeProcess(source, first));
  assert.equal(retry.id, first.session.id);
  assert.equal(reopened.activeProviderSession(threadId, "codex"), null);
  const active = reopened.activeProviderSession(threadId, "claude");
  assert.ok(active);
  assert.equal(active.id, second.session.id);
  assert.equal(active.model, "model-three");
  assert.equal(active.effort, "high");
  await Effect.runPromise(deactivateProviderSessionsInNativeProcess(source, threadId));
  const sessions = reopened.listProviderSessions(threadId);
  assert.equal(sessions.length, 2);
  assert.ok(sessions.every((session) => session.state === "inactive"));
  assert.deepEqual(reopened.connection.prepare("PRAGMA foreign_key_check").all(), []);
  const report = {
    activeAfterRetry: active.provider,
    model: active.model,
    effort: active.effort,
    inactive: sessions.length,
  };
  await writeFile(join(output, "report.json"), JSON.stringify(report, null, 2));
} finally {
  reopened.close();
}
