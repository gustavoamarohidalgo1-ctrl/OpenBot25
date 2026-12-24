import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { CodexArchiveRetries } from "../src/backend/agent/codex-archive-retries";
import type { AgentClient } from "../src/backend/agent-client";
import { AppServerError } from "../src/backend/codex-app-server-error";
import { ProviderClientOperationError } from "../src/backend/provider-client-effects";

const outDir = join(import.meta.dir, "..", ".openbot-build", "codex-archive-retries-native-e2e");
mkdirSync(outDir, { recursive: true });
const path = join(outDir, "pending.json");

const FAILURES = {
  inUse: new AppServerError("The thread already has an active writer.", -32600),
  missing: new AppServerError("no rollout found for thread id t1", -32600),
  other: new Error("offline"),
};
type Failure = keyof typeof FAILURES;

interface Scenario {
  readonly name: string;
  readonly newestTurn?: string | { readonly failure: Failure };
  readonly archiveFailure?: Failure;
  readonly pending: Readonly<Record<string, string>>;
  readonly logged: number;
}

interface CaseResult extends Omit<Scenario, "newestTurn" | "archiveFailure"> {
  readonly pass: boolean;
}

const results: CaseResult[] = [];

async function run(action: "archive" | "retry", scenario: Scenario): Promise<void> {
  rmSync(path, { force: true });
  if (action === "retry") writeFileSync(path, '{"t1":"turn-1"}');
  let logged = 0;
  const retries = new CodexArchiveRetries({
    path: () => path,
    logFailure: () => {
      logged += 1;
    },
  });
  const { newestTurn, archiveFailure } = scenario;
  const fail = (failure: Failure) => Effect.fail(new ProviderClientOperationError({ cause: FAILURES[failure] }));
  const client: Pick<AgentClient, "provider" | "archiveThread" | "newestTurnId"> = {
    provider: "codex",
    archiveThread: () => (archiveFailure ? fail(archiveFailure) : Effect.void),
    ...(newestTurn === undefined
      ? {}
      : { newestTurnId: () => (typeof newestTurn === "string" ? Effect.succeed(newestTurn) : fail(newestTurn.failure)) }),
  };
  await Effect.runPromise(action === "archive" ? retries.archive(client, "t1") : retries.retry(client));
  let pending = "{}";
  try {
    pending = readFileSync(path, "utf8");
  } catch {}
  const pass = pending === JSON.stringify(scenario.pending) && logged === scenario.logged;
  results.push({ name: `${action}:${scenario.name}`, pending: JSON.parse(pending), logged, pass });
}

const KEPT = { t1: "turn-1" };
const archiveCases: readonly Scenario[] = [
  { name: "success-done", newestTurn: "turn-1", pending: {}, logged: 0 },
  { name: "success-no-newest-capability", pending: {}, logged: 0 },
  { name: "in-use-schedule", newestTurn: "turn-1", archiveFailure: "inUse", pending: KEPT, logged: 0 },
  { name: "in-use-no-capability", archiveFailure: "inUse", pending: {}, logged: 1 },
  { name: "other-failure-log", newestTurn: "turn-1", archiveFailure: "other", pending: {}, logged: 1 },
  { name: "newest-failed", newestTurn: { failure: "other" }, archiveFailure: "inUse", pending: {}, logged: 1 },
];
const retryCases: readonly Scenario[] = [
  { name: "no-capability", pending: KEPT, logged: 0 },
  { name: "newest-missing", newestTurn: { failure: "missing" }, pending: {}, logged: 0 },
  { name: "newest-failed-other", newestTurn: { failure: "other" }, pending: KEPT, logged: 0 },
  { name: "replaced-turn", newestTurn: "turn-2", pending: {}, logged: 0 },
  { name: "archive-success", newestTurn: "turn-1", pending: {}, logged: 0 },
  { name: "archive-missing", newestTurn: "turn-1", archiveFailure: "missing", pending: {}, logged: 0 },
  { name: "archive-in-use", newestTurn: "turn-1", archiveFailure: "inUse", pending: KEPT, logged: 0 },
  { name: "archive-other-logs", newestTurn: "turn-1", archiveFailure: "other", pending: KEPT, logged: 1 },
];
for (const scenario of archiveCases) await run("archive", scenario);
for (const scenario of retryCases) await run("retry", scenario);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} codex archive retries case(s) differ. See ${join(outDir, "report.json")}`);
}
