import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { toRoutineDecision, toRunDecision } from "../src/backend/agent-routine-store";
import type { OwnedRoutine, OwnedRoutineRun } from "../src/backend/routine-store";
import { nativeInlineAdapter } from "../src/backend/native-request";
const agentRoutinePublicOps = nativeInlineAdapter("agent-routine-public", "openbot_native_agent_routine_public_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "agent-routine-public-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}

function withDisabled<T>(run: () => T): T {
  process.env.OPENBOT_AGENT_ROUTINE_PUBLIC_DISABLED = "1";
  try {
    return run();
  } finally {
    delete process.env.OPENBOT_AGENT_ROUTINE_PUBLIC_DISABLED;
  }
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const ownedRoutine: OwnedRoutine = JSON.parse(
  JSON.stringify({
    id: "r1",
    ownerId: "a1",
    name: "Morning",
    instruction: "Say hi",
    active: true,
    timezone: "UTC",
    limitPolicy: "wait",
    createdAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-01-01T00:00:00.000Z",
    trigger: {
      id: "tr1",
      routineId: "r1",
      schedule: { kind: "daily", time: "09:00" },
      nextRunAt: "2026-01-02T09:00:00.000Z",
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:00:00.000Z",
    },
  }),
);
const ownedRun: OwnedRoutineRun = JSON.parse(
  JSON.stringify({
    id: "run1",
    routineId: "r1",
    ownerId: "a1",
    handleId: "delivery-1",
    triggerId: "tr1",
    kind: "scheduled",
    scheduledFor: "2026-01-02T09:00:00.000Z",
    routineName: "Morning",
    instruction: "Say hi",
    status: "queued",
    error: null,
    createdAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-01-01T00:00:00.000Z",
  }),
);

const cases: Case[] = [
  {
    name: "to-routine",
    run: () => toRoutineDecision(ownedRoutine),
    native: () =>
      agentRoutinePublicOps.agentRoutinePublicAllNative("toRoutine", JSON.parse(JSON.stringify(ownedRoutine))),
  },
  {
    name: "to-run",
    run: () => toRunDecision(ownedRun),
    native: () => agentRoutinePublicOps.agentRoutinePublicAllNative("toRun", JSON.parse(JSON.stringify(ownedRun))),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = withDisabled(() => entry.run());
  const native = entry.native();
  const wired = entry.run();
  const fallback = withDisabled(() => entry.run());
  const pass = matches(wired, expected) && matches(fallback, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(
    `${report.failed} agent-routine-public-native-e2e case(s) differ. See ${join(outDir, "report.json")}`,
  );
}
