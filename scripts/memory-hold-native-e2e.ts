import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { MemoryHold } from "../src/backend/agent/memory-hold";
import type { HostMemory, HostMemoryLevel } from "../src/backend/host-memory";
import { attemptNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const memoryRule = (op: string, input: Record<string, string | number | boolean | null>) =>
  attemptNative(() => bridgeValue({ op: `turnLogic.${op}`, ...input }));
const memoryHoldDrainNative = (level: string) => memoryRule("memoryDrainGate", { level });
const memoryHoldTurnLimitNative = (chosenKind: string, chosenValue: number | null, memoryLimit: number | null) =>
  memoryRule("memoryTurnLimit", {
    chosenKind,
    chosenValue: Number.isNaN(chosenValue) ? "NaN" : chosenValue,
    memoryLimit,
  });
const memoryHoldToldNative = (alreadyTold: boolean) => memoryRule("memoryToldDecision", { alreadyTold });
const memoryHoldNoticeSuppressedNative = (releaseFailed: boolean, critical: boolean) =>
  memoryRule("memoryNoticeSuppressed", { releaseFailed, critical });

interface SampledPlan {
  critical: boolean;
  releaseQuiet: boolean;
  releaseIdle: boolean;
  resetReleaseFailed: boolean;
  clearTold: boolean;
}

function memoryHoldSampledPlanNative(input: {
  level: string;
  criticalReleased: boolean;
  releasing: boolean;
  toldCount: number;
}): SampledPlan | undefined {
  const value = memoryRule("memorySampledPlan", input);
  return value === undefined ? undefined : JSON.parse(JSON.stringify(value));
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "memory-hold-native-e2e");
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

record("drain:ok", memoryHoldDrainNative("ok") === true, true);
record("drain:low", memoryHoldDrainNative("low") === false, true);
record("drain:critical", memoryHoldDrainNative("critical") === false, true);
record("drain:unknown", memoryHoldDrainNative("weird") === false, true);
record("drain:accented-text", memoryHoldDrainNative("café") === false, true);

record("limit:unlimited", memoryHoldTurnLimitNative("unlimited", null, 8) === null, true);
record("limit:chosen", memoryHoldTurnLimitNative("number", 4, 8) === 4, true);
record("limit:memory", memoryHoldTurnLimitNative("none", null, 8) === 8, true);
record("limit:none", memoryHoldTurnLimitNative("none", null, null) === null, true);
record("limit:nan-fallback", memoryHoldTurnLimitNative("number", Number.NaN, 8) === undefined, false);

record("told:first", memoryHoldToldNative(false) === true, true);
record("told:repeat", memoryHoldToldNative(true) === false, true);

record("notice:first-failure", memoryHoldNoticeSuppressedNative(false, false) === false, true);
record("notice:suppressed-repeat", memoryHoldNoticeSuppressedNative(true, false) === true, true);
record("notice:critical-override", memoryHoldNoticeSuppressedNative(true, true) === false, true);

function plan(level: string, criticalReleased: boolean, releasing: boolean, toldCount: number) {
  return memoryHoldSampledPlanNative({ level, criticalReleased, releasing, toldCount });
}

record(
  "plan:ok-resets",
  (() => {
    const value = plan("ok", true, false, 2);
    return value?.resetReleaseFailed === true && value.clearTold === true && value.releaseQuiet === false;
  })(),
  true,
);
record(
  "plan:warn-with-told",
  (() => {
    const value = plan("low", false, false, 1);
    return value?.releaseQuiet === true && value.releaseIdle === true && value.critical === false;
  })(),
  true,
);
record(
  "plan:warn-without-told",
  (() => {
    const value = plan("low", false, false, 0);
    return value?.releaseQuiet === true && value.releaseIdle === false;
  })(),
  true,
);
record(
  "plan:critical-first",
  (() => {
    const value = plan("critical", false, false, 0);
    return value?.critical === true && value.releaseIdle === true;
  })(),
  true,
);
record(
  "plan:critical-already-released",
  (() => {
    const value = plan("critical", true, false, 0);
    return value?.critical === false && value.releaseQuiet === true && value.releaseIdle === false;
  })(),
  true,
);
record(
  "plan:releasing-guard",
  (() => {
    const value = plan("low", false, true, 3);
    return value?.releaseQuiet === false && value.releaseIdle === false;
  })(),
  true,
);
record("plan:negative-count-fallback", plan("low", false, false, -1) === undefined, false);
record("plan:fractional-count-fallback", plan("low", false, false, 1.5) === undefined, false);


class FakeMemory implements HostMemory {
  levelNow: HostMemoryLevel = "ok";
  limitNow: number = 8;
  readonly hostedPlan = false;

  level(): HostMemoryLevel {
    return this.levelNow;
  }

  turnLimit(): number {
    return this.limitNow;
  }

  reserveTurn(): () => void {
    return () => undefined;
  }

  subscribe(): () => void {
    return () => undefined;
  }
}

interface HookLog {
  readonly releases: string[];
  readonly errors: string[];
  retries: number;
  scheduled: number;
}

function makeHold(memory: FakeMemory, chosen: () => number | "unlimited" | null) {
  const log: HookLog = { releases: [], errors: [], retries: 0, scheduled: 0 };
  const hold = new MemoryHold({
    memory,
    chosenTurnLimit: chosen,
    hooks: {
      scheduleAll: () => {
        log.scheduled += 1;
      },
      retryWaiting: () => {
        log.retries += 1;
      },
      releaseIdleThreads: () =>
        Effect.sync(() => {
          log.releases.push("idle");
        }),
      releaseQuietBackgroundThreads: () =>
        Effect.sync(() => {
          log.releases.push("quiet");
        }),
      releaseIdleBrowserTabs: () =>
        Effect.sync(() => {
          log.releases.push("tabs");
        }),
      emitError: (code, _error, agentId) => {
        log.errors.push(agentId ? `${code}:${agentId}` : code);
      },
    },
  });
  return { hold, log };
}

{
  const memory = new FakeMemory();
  memory.levelNow = "low";
  const { hold, log } = makeHold(memory, () => null);
  record("wired:drain-low", hold.mayDrain("agent-a") === false, true);
  memory.levelNow = "ok";
  record("wired:drain-ok", hold.mayDrain("agent-a") === true, true);
  hold.held("agent-a");
  hold.held("agent-a");
  hold.held("agent-b");
  record(
    "wired:held-once-per-agent",
    JSON.stringify(log.errors) === JSON.stringify(["host_memory_low:agent-a", "host_memory_low:agent-b"]),
    true,
  );
  await Effect.runPromise(hold.dispose());
}

{
  const memory = new FakeMemory();
  memory.limitNow = 8;
  const chosen = makeHold(memory, () => 4).hold.turnLimit();
  record("wired:limit-chosen-wins", chosen === 4, true);
  const memoryOnly = makeHold(memory, () => null).hold.turnLimit();
  record("wired:limit-memory-fallback", memoryOnly === 8, true);
  const unlimited = makeHold(memory, () => "unlimited").hold.turnLimit();
  record("wired:limit-unlimited", unlimited === null, true);
}

{
  const memory = new FakeMemory();
  memory.levelNow = "low";
  const { hold } = makeHold(memory, () => null);
  hold.start();
  hold.held("agent-a");
  await Effect.runPromise(hold.dispose());
  record("wired:start-held-no-crash", hold.mayDrain("agent-a") === false, true);
}

{
  process.env.OPENBOT_MEMORY_HOLD_DISABLED = "1";
  const memory = new FakeMemory();
  memory.levelNow = "critical";
  const { hold, log } = makeHold(memory, () => null);
  record("wired:disabled-env-fallback", hold.mayDrain("agent-a") === false && hold.turnLimit() === 8, false);
  hold.held("agent-a");
  record("wired:disabled-env-held", JSON.stringify(log.errors) === JSON.stringify(["host_memory_low:agent-a"]), false);
  await Effect.runPromise(hold.dispose());
  delete process.env.OPENBOT_MEMORY_HOLD_DISABLED;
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
  throw new Error(`${report.failed} memory hold case(s) differ. See ${join(outDir, "report.json")}`);
}
