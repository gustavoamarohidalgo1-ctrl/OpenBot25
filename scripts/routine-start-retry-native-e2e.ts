import type { NativeRecord } from "../src/backend/native-protocol-types";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { RoutineStartRetry } from "../src/backend/agent/routine-start-retry";
import { nativeAdapter } from "../src/backend/native-request";

type RoutineStartWaitEntry = NativeRecord<"RoutineStartWaitEntry">;
const callNative = nativeAdapter("agent/routine-start-retry");
function routineStartDelayNative(attempts: number, repeatLast: boolean): number | null | undefined { if (!Number.isInteger(attempts) || attempts < 0)
    return undefined; if (typeof repeatLast !== "boolean")
    return undefined; const result = callNative({ op: "delayFor", attempts, repeatLast }); if (!result || typeof result.hasDelay !== "boolean")
    return undefined; if (!result.hasDelay)
    return result.delayMs === null ? null : undefined; return typeof result.delayMs === "number" && Number.isFinite(result.delayMs) ? result.delayMs : undefined; }
const isWaitEntry = (value: RoutineStartWaitEntry): boolean => typeof value.agentId === "string" && typeof value.hasTimer === "boolean";
function routineStartAgentWaitingNative(agentId: string, entries: readonly RoutineStartWaitEntry[]): boolean | undefined { if (typeof agentId !== "string")
    return undefined; if (!Array.isArray(entries) || !entries.every(isWaitEntry))
    return undefined; return callNative.select("boolean", { op: "agentWaiting", agentId, entries }, "waiting"); }

const { routineStartWaitingNative } = nativeAdapter("agent/routine-start-retry").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-start-retry-native-e2e");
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

void waitFor;

interface DelayCase {
  readonly name: string;
  readonly attempts: number;
  readonly repeatLast: boolean;
  readonly expected: number | null;
}

const delayCases: DelayCase[] = [
  { name: "attempt-0", attempts: 0, repeatLast: false, expected: 300_000 },
  { name: "attempt-1", attempts: 1, repeatLast: false, expected: 900_000 },
  { name: "attempt-2", attempts: 2, repeatLast: false, expected: 1_800_000 },
  { name: "attempt-3-exhausted", attempts: 3, repeatLast: false, expected: null },
  { name: "attempt-3-repeat", attempts: 3, repeatLast: true, expected: 1_800_000 },
  { name: "attempt-10-repeat", attempts: 10, repeatLast: true, expected: 1_800_000 },
  { name: "attempt-10-exhausted", attempts: 10, repeatLast: false, expected: null },
];

for (const entry of delayCases) {
  const native = routineStartDelayNative(entry.attempts, entry.repeatLast);
  record(`delay:${entry.name}`, native === entry.expected, native !== undefined);
}

record("delay:negative-fallback", routineStartDelayNative(-1, false) === undefined, false);
record("delay:fractional-fallback", routineStartDelayNative(1.5, false) === undefined, false);
record("delay:nan-fallback", routineStartDelayNative(Number.NaN, false) === undefined, false);

interface WaitingCase {
  readonly name: string;
  readonly hasTimer: boolean;
  readonly providerMatches: boolean;
  readonly expected: boolean;
}

const waitingCases: WaitingCase[] = [
  { name: "timer-and-match", hasTimer: true, providerMatches: true, expected: true },
  { name: "timer-mismatch", hasTimer: true, providerMatches: false, expected: false },
  { name: "no-timer-match", hasTimer: false, providerMatches: true, expected: false },
  { name: "no-timer-mismatch", hasTimer: false, providerMatches: false, expected: false },
];

for (const entry of waitingCases) {
  const native = routineStartWaitingNative(entry.hasTimer, entry.providerMatches);
  record(`waiting:${entry.name}`, native === entry.expected, native !== undefined);
}

interface AgentWaitingCase {
  readonly name: string;
  readonly agentId: string;
  readonly entries: readonly { readonly agentId: string; readonly hasTimer: boolean }[];
  readonly expected: boolean;
}

const agentWaitingCases: AgentWaitingCase[] = [
  {
    name: "first-match",
    agentId: "agent-a",
    entries: [
      { agentId: "agent-a", hasTimer: true },
      { agentId: "agent-b", hasTimer: true },
    ],
    expected: true,
  },
  {
    name: "later-match",
    agentId: "agent-b",
    entries: [
      { agentId: "agent-a", hasTimer: true },
      { agentId: "agent-b", hasTimer: true },
    ],
    expected: true,
  },
  {
    name: "no-match",
    agentId: "agent-c",
    entries: [{ agentId: "agent-a", hasTimer: true }],
    expected: false,
  },
  {
    name: "timer-null-skipped",
    agentId: "agent-a",
    entries: [
      { agentId: "agent-a", hasTimer: false },
      { agentId: "agent-b", hasTimer: true },
    ],
    expected: false,
  },
  { name: "empty-entries", agentId: "agent-a", entries: [], expected: false },
];

for (const entry of agentWaitingCases) {
  const native = routineStartAgentWaitingNative(entry.agentId, entry.entries);
  record(`agent-waiting:${entry.name}`, native === entry.expected, native !== undefined);
}

record(
  "agent-waiting-nonascii-fallback",
  routineStartAgentWaitingNative("café-agent", [{ agentId: "café-agent", hasTimer: true }]) === undefined,
  false,
);

process.env.OPENBOT_ROUTINE_START_RETRY_DISABLED = "1";
record("disabled-env:delay-fallback", routineStartDelayNative(0, false) === undefined, false);
record("disabled-env:waiting-fallback", routineStartWaitingNative(true, true) === undefined, false);
delete process.env.OPENBOT_ROUTINE_START_RETRY_DISABLED;

{
  const retried: string[] = [];
  const retry = new RoutineStartRetry({
    retry: (deliveryId, agentId, provider) => {
      retried.push(`${deliveryId}/${agentId}/${provider}`);
    },
  });
  const armed = retry.schedule("d1", "agent-a", "codex");
  const waitingNow = retry.waiting("d1", "codex");
  const waitingOther = retry.waiting("d1", "claude");
  const agentWaitingNow = retry.agentWaits("agent-a");
  const agentWaitingOther = retry.agentWaits("agent-b");
  record("wired:schedule-arms", armed && waitingNow && !waitingOther && agentWaitingNow && !agentWaitingOther, true);
  retry.providerResumed("codex");
  record("wired:provider-resumed-clears", !retry.waiting("d1", "codex") && !retry.agentWaits("agent-a"), true);
  const rearmed = retry.schedule("d1", "agent-a", "codex");
  retry.forget("d1");
  await delay(50);
  record("wired:forget-before-fire", rearmed && retried.length === 0, true);
  retry.dispose();
}

{
  const retried: string[] = [];
  const retry = new RoutineStartRetry({
    retry: (deliveryId) => {
      retried.push(deliveryId);
    },
  });
  const first = retry.schedule("d1", "agent-a", "claude", true);
  const second = retry.schedule("d1", "agent-a", "claude", true);
  const third = retry.schedule("d1", "agent-a", "claude", true);
  const fourth = retry.schedule("d1", "agent-a", "claude", true);
  record(
    "wired:repeat-last-keeps-scheduling",
    first && second && third && fourth && retry.waiting("d1", "claude"),
    true,
  );
  retry.forget("d1");
  retry.dispose();
}

{
  const retried: string[] = [];
  const retry = new RoutineStartRetry({
    retry: (deliveryId) => {
      retried.push(deliveryId);
    },
  });
  retry.schedule("d1", "agent-a", "codex");
  retry.schedule("d1", "agent-a", "codex");
  retry.schedule("d1", "agent-a", "codex");
  const exhausted = retry.schedule("d1", "agent-a", "codex");
  record("wired:exhaust-returns-false", exhausted === false && !retry.waiting("d1", "codex"), true);
  retry.dispose();
}

process.env.OPENBOT_ROUTINE_START_RETRY_DISABLED = "1";

{
  const retried: string[] = [];
  const retry = new RoutineStartRetry({
    retry: (deliveryId) => {
      retried.push(deliveryId);
    },
  });
  let threw = false;
  try {
    retry.schedule("d1", "agent-a", "codex");
  } catch {
    threw = true;
  }
  record("wired:disabled-env-requires-native", threw && retried.length === 0, false);
  retry.dispose();
}
delete process.env.OPENBOT_ROUTINE_START_RETRY_DISABLED;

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
  throw new Error(`${report.failed} routine start retry case(s) differ. See ${join(outDir, "report.json")}`);
}
