import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { sessionReply } from "../src/backend/messaging/whatsapp/whatsapp-session-native";
import { nativeLibrary } from "../src/backend/native-request";

const sessionNative = nativeLibrary("messaging/whatsapp/whatsapp-session");
const whatsappSessionOps = {
  whatsappBackoffDelayNative: (attempt: number, random: number) =>
    sessionNative.select("number", { op: "backoffDelay", attempt, random }, "delay"),
};

const BACKOFF_START_MS = 2_000;
const BACKOFF_MAX_MS = 30_000;
const BACKOFF_FACTOR = 1.8;
const BACKOFF_JITTER = 0.25;

function startSession(pairing: boolean): number {
  const { handle } = sessionReply("sessionCreate", { pairing });
  sessionReply("sessionStart", { handle, linked: true, codeLink: false });
  return handle;
}

const updateSession = (handle: number, fields: DynamicRecord) =>
  sessionReply("sessionUpdate", {
    handle,
    socketSame: true,
    hasQr: false,
    connectionOpen: false,
    connectionClose: false,
    error: null,
    linked: false,
    now: 0,
    random: 0,
    ...fields,
  });

const closeSession = (handle: number, code: number | undefined, random = 0) =>
  updateSession(handle, {
    connectionClose: true,
    error: code === undefined ? null : { output: { statusCode: code } },
    random,
  });

function sessionDelay(attempt: number, random: number): number {
  const handle = startSession(false);
  for (let earlier = 0; earlier < attempt; earlier += 1) closeSession(handle, 500);
  return closeSession(handle, 500, random).delay;
}

function formulaDelay(attempt: number, random: number): number {
  const base = Math.min(BACKOFF_MAX_MS, BACKOFF_START_MS * BACKOFF_FACTOR ** attempt);
  return Math.round(base * (1 - BACKOFF_JITTER + 2 * BACKOFF_JITTER * random));
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "whatsapp-session-native-e2e");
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

function closeIs(
  code: number | undefined,
  pairing: boolean,
  restartedOnce: boolean,
  codeShown: boolean,
  expected: string,
): boolean {
  const handle = startSession(pairing);
  if (restartedOnce) closeSession(handle, 515);
  if (codeShown) updateSession(handle, { hasQr: true });
  return closeSession(handle, code).decision === expected;
}

record("close:fatal-logged-out", closeIs(401, false, false, true, "fatal"), true);
record("close:fatal-forbidden", closeIs(403, false, false, true, "fatal"), true);
record("close:fatal-multidevice", closeIs(411, true, false, false, "fatal"), true);
record("close:replaced", closeIs(440, false, false, true, "replaced"), true);
record("close:restart-required", closeIs(515, true, false, false, "restart"), true);
record("close:pairing-unreachable-nocode", closeIs(undefined, true, false, false, "unreachable"), true);
record("close:pairing-unreachable-closed", closeIs(428, true, false, false, "unreachable"), true);
record("close:pairing-timeout-first", closeIs(408, true, false, true, "restart"), true);
record("close:pairing-timeout-after-restart", closeIs(408, true, true, true, "timeout"), true);
record("close:timeout-not-pairing", closeIs(408, false, true, true, "retry"), true);
record("close:no-code-not-pairing", closeIs(undefined, false, false, false, "retry"), true);
record("close:closed-not-pairing", closeIs(428, false, false, false, "retry"), true);
record("close:bad-session-retry", closeIs(500, true, true, true, "retry"), true);
record("close:pairing-shown-retry", closeIs(428, true, true, true, "retry"), true);

record("backoff:attempt0-random0", whatsappSessionOps.whatsappBackoffDelayNative(0, 0) === 1500, true);
record("backoff:attempt0-random-half", whatsappSessionOps.whatsappBackoffDelayNative(0, 0.5) === 2000, true);
record("backoff:attempt0-random1", whatsappSessionOps.whatsappBackoffDelayNative(0, 1) === 2500, true);
record("backoff:attempt1-random0", whatsappSessionOps.whatsappBackoffDelayNative(1, 0) === 2700, true);
record("backoff:attempt2-random0", whatsappSessionOps.whatsappBackoffDelayNative(2, 0) === 4860, true);
record("backoff:attempt4-rounding", whatsappSessionOps.whatsappBackoffDelayNative(4, 0) === 15746, true);
record("backoff:cap-attempt5", whatsappSessionOps.whatsappBackoffDelayNative(5, 0) === 22500, true);
record("backoff:cap-attempt100-half", whatsappSessionOps.whatsappBackoffDelayNative(100, 0.5) === 30000, true);
record("backoff:negative-attempt", whatsappSessionOps.whatsappBackoffDelayNative(-1, 0) === 833, true);
record("backoff:negative-two", whatsappSessionOps.whatsappBackoffDelayNative(-2, 0) === 463, true);

{
  const attempts = [0, 1, 2, 3, 4, 5, 10, -1, -2, 100, 2.5];
  const randoms = [0, 0.5, 0.999];
  for (const attempt of attempts) {
    for (const randomValue of randoms) {
      const reachable = Number.isInteger(attempt) && attempt >= 0;
      const delay = reachable
        ? sessionDelay(attempt, randomValue)
        : whatsappSessionOps.whatsappBackoffDelayNative(attempt, randomValue);
      record(`backoff:table-${attempt}-${randomValue}`, delay === formulaDelay(attempt, randomValue), true);
    }
  }
}

record(
  "nonfinite:attempt-fallback",
  whatsappSessionOps.whatsappBackoffDelayNative(Number.NaN, 0.5) === undefined,
  false,
);
record(
  "nonfinite:random-fallback",
  whatsappSessionOps.whatsappBackoffDelayNative(1, Number.POSITIVE_INFINITY) === undefined,
  false,
);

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
  throw new Error(`${report.failed} whatsapp session case(s) differ. See ${join(outDir, "report.json")}`);
}
