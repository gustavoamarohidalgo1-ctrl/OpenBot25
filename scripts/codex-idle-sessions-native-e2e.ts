import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect, Scope } from "effect";
import { CodexIdleSessions } from "../src/backend/agent/codex-idle-sessions";
import { createNativeRequest } from "../src/backend/native-request";
import type { AgentClient, AgentProvider, DiagnosticOrigin } from "../src/backend/agent-client";
import type { AppServerNotification, AppServerRequest } from "../src/backend/protocol";
import type { ProviderClientOperationError } from "../src/backend/provider-client-effects";

interface CodexIdleSessionEntry {
  externalThreadId: string;
  sameClient: boolean;
  idleSince: number;
  releasing: boolean;
}

const idleSessions = createNativeRequest("openbot_codex_idle_sessions", "utf8_growing");
const codexIdleReleaseSelectionNative = (entries: readonly CodexIdleSessionEntry[], limit: number) =>
  idleSessions.decode("codexIdleReleaseSelectionNative", { op: "releaseSelection", entries, limit });

const outDir = join(import.meta.dir, "..", ".openbot-build", "codex-idle-sessions-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function waitFor(predicate: () => boolean): Promise<boolean> {
  const deadline = Date.now() + 2000;
  while (Date.now() < deadline) {
    if (predicate()) return true;
    await delay(5);
  }
  return predicate();
}

function entry(
  externalThreadId: string,
  idleSince: number,
  sameClient: boolean = true,
  releasing: boolean = false,
): CodexIdleSessionEntry {
  return { externalThreadId, sameClient, idleSince, releasing };
}

interface SelectionCase {
  readonly name: string;
  readonly entries: readonly CodexIdleSessionEntry[];
  readonly limit: number;
  readonly expected: readonly string[] | undefined;
}

const selectionCases: SelectionCase[] = [
  {
    name: "oldest-first",
    entries: [entry("t1", 300), entry("t2", 100), entry("t3", 200)],
    limit: 1,
    expected: ["t2", "t3"],
  },
  {
    name: "ties-keep-input-order",
    entries: [entry("t1", 100), entry("t2", 100), entry("t3", 100)],
    limit: 1,
    expected: ["t1", "t2"],
  },
  {
    name: "filters",
    entries: [
      entry("other-client", 50, false),
      entry("busy", 0),
      entry("releasing", 10, true, true),
      entry("old", 500),
      entry("new", 900),
    ],
    limit: 0,
    expected: ["old", "new"],
  },
  { name: "limit-at-count", entries: [entry("t1", 100), entry("t2", 200)], limit: 2, expected: [] },
  { name: "limit-above-count", entries: [entry("t1", 100), entry("t2", 200)], limit: 9, expected: [] },
  {
    name: "one-excess",
    entries: [entry("t3", 300), entry("t1", 100), entry("t2", 200)],
    limit: 2,
    expected: ["t1"],
  },
  {
    name: "fractional-limit",
    entries: [entry("t1", 1), entry("t2", 2), entry("t3", 3), entry("t4", 4)],
    limit: 1.5,
    expected: ["t1", "t2"],
  },
  { name: "negative-limit", entries: [entry("t2", 200), entry("t1", 100)], limit: -3, expected: ["t1", "t2"] },
  { name: "empty-entries", entries: [], limit: 0, expected: [] },
  {
    name: "infinite-idle-fallback",
    entries: [entry("t1", Number.POSITIVE_INFINITY)],
    limit: 0,
    expected: undefined,
  },
  { name: "nan-limit-fallback", entries: [entry("t1", 100)], limit: Number.NaN, expected: undefined },
];

for (const entryCase of selectionCases) {
  const native = codexIdleReleaseSelectionNative(entryCase.entries, entryCase.limit);
  const pass =
    native !== undefined &&
    entryCase.expected !== undefined &&
    JSON.stringify(native) === JSON.stringify(entryCase.expected)
      ? true
      : native === undefined && entryCase.expected === undefined;
  record(`selection:${entryCase.name}`, pass, native !== undefined);
}

class FakeClient implements AgentClient {
  readonly provider: AgentProvider = "codex";
  readonly running = true;

  start(): void {}

  stop(): Effect.Effect<void, ProviderClientOperationError> {
    return Effect.void;
  }

  request<T>(): Effect.Effect<T, ProviderClientOperationError> {
    return Effect.die("unused");
  }

  notify(): void {}

  respond(): void {}

  respondError(): void {}

  on(event: "notification", listener: (notification: AppServerNotification) => void): this;
  on(event: "request", listener: (request: AppServerRequest) => void): this;
  on(event: "diagnostic", listener: (message: string, origin?: DiagnosticOrigin) => void): this;
  on(_event: string, _listener: unknown): this {
    return this;
  }

  once(event: "exit", listener: (error: Error) => void): this;
  once(_event: string, _listener: unknown): this {
    return this;
  }

  off(event: "notification", listener: (notification: AppServerNotification) => void): this;
  off(event: "request", listener: (request: AppServerRequest) => void): this;
  off(event: "exit", listener: (error: Error) => void): this;
  off(_event: string, _listener: unknown): this {
    return this;
  }
}

function makeSessions(
  released: string[],
  idleLimit: number,
  labels: ReadonlyMap<AgentClient, string>,
): CodexIdleSessions {
  const scope = Scope.makeUnsafe();
  return new CodexIdleSessions({
    releaseAfterMs: 3_600_000,
    idleLimit,
    scope: () => scope,
    tracks: () => true,
    release: (threadId, client) =>
      Effect.sync(() => {
        released.push(`${labels.get(client) ?? "?"}:${threadId}`);
        return "released" as const;
      }),
  });
}

{
  const released: string[] = [];
  const clientA = new FakeClient();
  const sessions = makeSessions(released, 1, new Map([[clientA, "A"]]));
  sessions.idle("t1", clientA);
  sessions.idle("t2", clientA);
  sessions.idle("t3", clientA);
  const done = await waitFor(() => released.length === 2);
  record("wired:over-limit-oldest-first", done && released[0] === "A:t1" && released[1] === "A:t2", true);
  sessions.dispose();
}

{
  const released: string[] = [];
  const clientA = new FakeClient();
  const sessions = makeSessions(released, 10, new Map([[clientA, "A"]]));
  sessions.idle("busy", clientA);
  sessions.busy("busy", clientA);
  sessions.idle("t2", clientA);
  sessions.releaseIdle();
  const done = await waitFor(() => released.length === 1);
  record("wired:busy-never-released", done && released[0] === "A:t2", true);
  sessions.dispose();
}

{
  const released: string[] = [];
  const clientA = new FakeClient();
  const clientB = new FakeClient();
  const sessions = makeSessions(
    released,
    10,
    new Map([
      [clientA, "A"],
      [clientB, "B"],
    ]),
  );
  sessions.idle("a1", clientA);
  sessions.idle("a2", clientA);
  sessions.idle("b1", clientB);
  sessions.releaseIdle();
  const done = await waitFor(() => released.length === 3);
  record(
    "wired:release-idle-all-clients",
    done && JSON.stringify(released) === JSON.stringify(["A:a1", "A:a2", "B:b1"]),
    true,
  );
  sessions.dispose();
}

process.env.OPENBOT_CODEX_IDLE_SESSIONS_DISABLED = "1";
record("disabled-env:selection-fallback", codexIdleReleaseSelectionNative([entry("t1", 100)], 0) === undefined, false);

delete process.env.OPENBOT_CODEX_IDLE_SESSIONS_DISABLED;

const failed = results.filter((entryResult) => !entryResult.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entryResult) => entryResult.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} codex idle sessions case(s) differ. See ${join(outDir, "report.json")}`);
}
