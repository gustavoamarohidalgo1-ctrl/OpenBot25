import { EventEmitter } from "node:events";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PassThrough } from "node:stream";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import type { LaunchedProcess, ProcessLaunchOptions } from "../src/backend/process-launch";
import { launchedProcessOutput } from "../src/backend/process-launch-output";
import { nativeAdapter } from "../src/backend/native-request";

const { bufferChunkNative, processFinishNative } = nativeAdapter("process-launch-output").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "process-launch-output-native-e2e");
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

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface ChunkCase {
  readonly name: string;
  readonly chunkLength: number;
  readonly size: number;
  readonly maxBuffer: number;
  readonly nativeExpected: boolean;
}

const chunkCases: ChunkCase[] = [
  { name: "fits", chunkLength: 5, size: 10, maxBuffer: 100, nativeExpected: true },
  { name: "exact-fit", chunkLength: 90, size: 10, maxBuffer: 100, nativeExpected: true },
  { name: "overflow-truncate", chunkLength: 50, size: 80, maxBuffer: 100, nativeExpected: true },
  { name: "zero-room", chunkLength: 1, size: 100, maxBuffer: 100, nativeExpected: true },
  { name: "negative-room", chunkLength: 5, size: 120, maxBuffer: 100, nativeExpected: true },
  { name: "empty-chunk", chunkLength: 0, size: 10, maxBuffer: 100, nativeExpected: true },
  { name: "nan-fallback", chunkLength: Number.NaN, size: 0, maxBuffer: 100, nativeExpected: false },
];

for (const entry of chunkCases) {
  const room = entry.maxBuffer - entry.size;
  const expected =
    entry.chunkLength > room
      ? { kind: "truncate", take: Math.max(0, room), newSize: entry.maxBuffer }
      : { kind: "accept", newSize: entry.size + entry.chunkLength };
  const native = bufferChunkNative(entry.chunkLength, entry.size, entry.maxBuffer);
  record(
    `chunk:${entry.name}`,
    entry.nativeExpected ? same(native, expected) : native === undefined,
    native !== undefined,
  );
}

interface FinishCase {
  readonly name: string;
  readonly hasBufferFailure: boolean;
  readonly code: number | null;
  readonly signal: string | null;
  readonly expected: "buffer" | "succeed" | "fail";
}

const finishCases: FinishCase[] = [
  { name: "buffer-precedence", hasBufferFailure: true, code: 0, signal: null, expected: "buffer" },
  { name: "zero-code-succeeds", hasBufferFailure: false, code: 0, signal: null, expected: "succeed" },
  { name: "nonzero-fails", hasBufferFailure: false, code: 3, signal: null, expected: "fail" },
  { name: "signal-fails", hasBufferFailure: false, code: null, signal: "SIGTERM", expected: "fail" },
  { name: "null-code-fails", hasBufferFailure: false, code: null, signal: null, expected: "fail" },
  { name: "zero-code-with-signal-fails", hasBufferFailure: false, code: 0, signal: "SIGKILL", expected: "fail" },
];

for (const entry of finishCases) {
  const native = processFinishNative(entry);
  record(`finish:${entry.name}`, native === entry.expected, native !== undefined);
}

class FakeProcess extends EventEmitter implements LaunchedProcess {
  readonly pid = 4242;
  readonly stdin = new PassThrough();
  readonly stdout = new PassThrough();
  readonly stderr = new PassThrough();
  exitCode: number | null = null;
  signalCode: NodeJS.Signals | null = null;
  killed = false;

  kill(): boolean {
    this.killed = true;
    return true;
  }
}

function fakeLaunch(
  stdoutData: string,
  exitCode: number | null,
  signal: NodeJS.Signals | null,
): {
  launch: (options: ProcessLaunchOptions) => LaunchedProcess;
  child: FakeProcess;
} {
  const child = new FakeProcess();
  const launch = (): LaunchedProcess => {
    queueMicrotask(() => {
      if (stdoutData) child.stdout.write(stdoutData);
      child.stdout.end();
      child.stderr.end();
      child.exitCode = exitCode;
      child.signalCode = signal;
      child.emit("exit", exitCode, signal);
    });
    return child;
  };
  return { launch, child };
}

async function wiredOutcome(
  stdoutData: string,
  exitCode: number | null,
  signal: NodeJS.Signals | null,
  maxBuffer?: number,
): Promise<string> {
  const { launch } = fakeLaunch(stdoutData, exitCode, signal);
  try {
    const output = await Effect.runPromise(
      launchedProcessOutput(launch, {
        command: "mycmd",
        args: ["arg1"],
        env: {},
        ...(maxBuffer === undefined ? {} : { maxBuffer }),
      }),
    );
    return `ok:${JSON.stringify(output)}`;
  } catch (error) {
    const causeRecord = isDynamicRecord(error) && isDynamicRecord(error.cause) ? error.cause : undefined;
    const message = causeRecord && typeof causeRecord.message === "string" ? causeRecord.message : "unknown";
    return `fail:${message}`;
  }
}

const wiredCases: Array<{ name: string; run: () => Promise<string>; expected: string }> = [
  { name: "success-output", run: () => wiredOutcome("hello", 0, null), expected: 'ok:{"stdout":"hello","stderr":""}' },
  { name: "nonzero-exit", run: () => wiredOutcome("out text", 3, null), expected: "fail:Command failed: mycmd arg1\n" },
  {
    name: "buffer-overflow",
    run: () => wiredOutcome("12345678", 0, null, 5),
    expected: "fail:stdout maxBuffer length exceeded",
  },
];

for (const entry of wiredCases) {
  const wired = await entry.run();
  record(`wired:${entry.name}`, wired === entry.expected, true);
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
  throw new Error(`${report.failed} process output case(s) differ. See ${join(outDir, "report.json")}`);
}
