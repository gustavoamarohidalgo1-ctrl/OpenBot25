import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { nativeAdapter, nativeCall } from "../src/backend/native-request";

const walCheckpointerOps = nativeAdapter("database/wal-checkpointer").api;

const request = nativeCall("openbot_native_database_thread_ops_v1");
const ask = (op: string, fields: object) => request<{ value: unknown }>({ op, ...fields }).value;
const adaptCommitsPerCheckpoint = (frames: number, commitsSinceCheckpoint: number) =>
  ask("adaptCommitsPerCheckpoint", { frames, commitsSinceCheckpoint });
const checkpointPages = (backstop: boolean) => ask("checkpointPages", { backstop });
const checkpointResult = (message: unknown) => ask("checkpointResult", { message });

const WORKER_CHECKPOINT_FRAMES = 2000;

function adaptFloor(perCommit: number): number {
  return Math.floor(WORKER_CHECKPOINT_FRAMES / perCommit);
}

const COMMITS_PER_CHECKPOINT = 64;

function clampCommits(commits: number): number {
  return Math.max(1, Math.min(COMMITS_PER_CHECKPOINT, commits));
}

function commitsBelow(commits: number, perCheckpoint: number): boolean {
  return commits < perCheckpoint;
}

function lastRequestGap(nowMs: number, lastRequestAt: number): number {
  return nowMs - lastRequestAt;
}

function stoppedOrRequested(stopped: boolean, requested: boolean): boolean {
  return stopped || requested;
}

function checkpointGapMs(perCheckpoint: number): number {
  return (1_000 * perCheckpoint) / COMMITS_PER_CHECKPOINT;
}

function framesPerCommit(frames: number, commitsSinceCheckpoint: number): number {
  return frames / Math.max(commitsSinceCheckpoint, 1);
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "wal-checkpointer-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly expected: unknown;
  readonly run: () => unknown;
  readonly native?: () => unknown;
}

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const cases: Case[] = [
  { name: "result-failure-frames", expected: { failure: "boom", frames: 12 }, run: () => checkpointResult({ failure: "boom", frames: 12 }) },
  { name: "result-frames-only", expected: { failure: null, frames: 5 }, run: () => checkpointResult({ frames: 5 }) },
  { name: "result-failure-only", expected: { failure: "x", frames: 0 }, run: () => checkpointResult({ failure: "x" }) },
  { name: "result-wrong-types", expected: { failure: 42, frames: 0 }, run: () => checkpointResult({ failure: 42, frames: "no" }) },
  { name: "result-text", expected: { failure: "Invalid checkpoint result", frames: 0 }, run: () => checkpointResult("text") },
  { name: "result-null", expected: { failure: "Invalid checkpoint result", frames: 0 }, run: () => checkpointResult(null) },
  { name: "result-array", expected: { failure: null, frames: 0 }, run: () => checkpointResult([1, 2]) },
  { name: "adapt-zero-frames", expected: 64, run: () => adaptCommitsPerCheckpoint(0, 10) },
  { name: "adapt-first-commit", expected: 1, run: () => adaptCommitsPerCheckpoint(2000, 0) },
  { name: "adapt-small-frames", expected: 64, run: () => adaptCommitsPerCheckpoint(20, 10) },
  { name: "adapt-mid-frames", expected: 10, run: () => adaptCommitsPerCheckpoint(2000, 10) },
  { name: "adapt-large-frames", expected: 5, run: () => adaptCommitsPerCheckpoint(4000, 10) },
  { name: "adapt-negative", expected: 64, run: () => adaptCommitsPerCheckpoint(-5, 10) },
  { name: "pages-backstop", expected: 8000, run: () => checkpointPages(true) },
  { name: "pages-main", expected: 2000, run: () => checkpointPages(false) },
  {
    name: "gap-full",
    expected: 1000,
    run: () => checkpointGapMs(64),
    native: () => walCheckpointerOps.checkpointGapMsNative(64),
  },
  {
    name: "gap-single",
    expected: 15.625,
    run: () => checkpointGapMs(1),
    native: () => walCheckpointerOps.checkpointGapMsNative(1),
  },
  {
    name: "gap-half",
    expected: 500,
    run: () => checkpointGapMs(32),
    native: () => walCheckpointerOps.checkpointGapMsNative(32),
  },
  {
    name: "frames-per-commit",
    expected: 20,
    run: () => framesPerCommit(200, 10),
    native: () => walCheckpointerOps.framesPerCommitNative(200, 10),
  },
  {
    name: "frames-per-commit-zero-since",
    expected: 50,
    run: () => framesPerCommit(50, 0),
    native: () => walCheckpointerOps.framesPerCommitNative(50, 0),
  },
  {
    name: "last-gap",
    expected: 3800,
    run: () => lastRequestGap(5000, 1200),
    native: () => walCheckpointerOps.lastRequestGapNative(5000, 1200),
  },
  {
    name: "clamp-high",
    expected: 64,
    run: () => clampCommits(500),
    native: () => walCheckpointerOps.clampCommitsNative(500),
  },
  {
    name: "clamp-low",
    expected: 1,
    run: () => clampCommits(0),
    native: () => walCheckpointerOps.clampCommitsNative(0),
  },
  {
    name: "adapt-floor",
    expected: 285,
    run: () => adaptFloor(7),
    native: () => walCheckpointerOps.adaptFloorNative(7),
  },
  {
    name: "stopped-or-requested",
    expected: true,
    run: () => stoppedOrRequested(false, true),
    native: () => walCheckpointerOps.stoppedOrRequestedNative(false, true),
  },
  {
    name: "stopped-or-requested-none",
    expected: false,
    run: () => stoppedOrRequested(false, false),
    native: () => walCheckpointerOps.stoppedOrRequestedNative(false, false),
  },
  {
    name: "commits-below",
    expected: true,
    run: () => commitsBelow(3, 64),
    native: () => walCheckpointerOps.commitsBelowNative(3, 64),
  },
  {
    name: "commits-at-limit",
    expected: false,
    run: () => commitsBelow(64, 64),
    native: () => walCheckpointerOps.commitsBelowNative(64, 64),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const expected = entry.expected;
  const native = entry.native ? entry.native() : entry.run();
  const wired = entry.run();
  const repeated = entry.run();
  const pass = matches(wired, expected) && matches(repeated, expected) && matches(native, expected);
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
  throw new Error(`${report.failed} wal-checkpointer-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
