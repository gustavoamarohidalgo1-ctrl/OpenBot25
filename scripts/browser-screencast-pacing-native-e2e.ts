import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createFramePacer } from "../src/backend/browser-screencast-pacing";
import { nativeAdapter } from "../src/backend/native-request";

const framePacerOfferNative = nativeAdapter("browser-screencast-pacing").api.framePacerOfferNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-screencast-pacing-native-e2e");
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

interface OfferCase {
  readonly name: string;
  readonly nowMs: number;
  readonly hasLast: boolean;
  readonly lastEmittedAt: number;
  readonly hasTimer: boolean;
  readonly minimumIntervalMs: number;
}

const cases: OfferCase[] = [
  { name: "first-frame-emits", nowMs: 1000, hasLast: false, lastEmittedAt: 0, hasTimer: false, minimumIntervalMs: 33 },
  { name: "elapsed-emits", nowMs: 1100, hasLast: true, lastEmittedAt: 1000, hasTimer: false, minimumIntervalMs: 33 },
  {
    name: "exact-boundary-emits",
    nowMs: 1033,
    hasLast: true,
    lastEmittedAt: 1000,
    hasTimer: false,
    minimumIntervalMs: 33,
  },
  {
    name: "within-interval-holds",
    nowMs: 1010,
    hasLast: true,
    lastEmittedAt: 1000,
    hasTimer: false,
    minimumIntervalMs: 33,
  },
  {
    name: "elapsed-but-timer-pending",
    nowMs: 1100,
    hasLast: true,
    lastEmittedAt: 1000,
    hasTimer: true,
    minimumIntervalMs: 33,
  },
  {
    name: "held-replacement-delay",
    nowMs: 1020,
    hasLast: true,
    lastEmittedAt: 1000,
    hasTimer: true,
    minimumIntervalMs: 33,
  },
  { name: "custom-interval", nowMs: 1030, hasLast: true, lastEmittedAt: 1000, hasTimer: false, minimumIntervalMs: 100 },
  {
    name: "zero-interval-emits",
    nowMs: 1000,
    hasLast: true,
    lastEmittedAt: 1000,
    hasTimer: false,
    minimumIntervalMs: 0,
  },
  { name: "clock-skew-holds", nowMs: 950, hasLast: true, lastEmittedAt: 1000, hasTimer: false, minimumIntervalMs: 33 },
];

function expectedDecision(entry: OfferCase): { kind: "emit" } | { kind: "hold"; delayMs: number } {
  if (!entry.hasLast) return { kind: "emit" };
  const wait = entry.minimumIntervalMs - (entry.nowMs - entry.lastEmittedAt);
  if (wait <= 0 && !entry.hasTimer) return { kind: "emit" };
  return { kind: "hold", delayMs: wait };
}

for (const entry of cases) {
  const native = framePacerOfferNative(entry);
  record(entry.name, JSON.stringify(native) === JSON.stringify(expectedDecision(entry)), native !== undefined);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolveSleep) => setTimeout(resolveSleep, ms));
}

async function wiredRun(): Promise<string[]> {
  const emitted: string[] = [];
  const pacer = createFramePacer<string>((frame) => emitted.push(frame), 10);
  pacer.offer("a");
  pacer.offer("b");
  pacer.offer("c");
  await sleep(40);
  pacer.offer("d");
  pacer.stop();
  return emitted;
}

const wired = await wiredRun();
record(
  "wired:pacer-flow",
  JSON.stringify(wired) === JSON.stringify(["a", "c", "d"]),
  true,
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
  throw new Error(`${report.failed} frame pacing case(s) differ. See ${join(outDir, "report.json")}`);
}
