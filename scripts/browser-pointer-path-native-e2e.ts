import { snapshotReply } from "../src/backend/browser-snapshot-native";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { Effect } from "effect";
import type { PointerPathRandoms, PointerPoint } from "../src/backend/browser-cdp-input";

const pointerPathNative = (from: PointerPoint | undefined, to: PointerPoint, randoms: PointerPathRandoms) =>
  Effect.sync(() => snapshotReply("snapshotPointerPath", "pointerPath", { args: { from: from ?? null, to, ...randoms } }));

const pointerPath = (from: PointerPoint | undefined, to: PointerPoint, randoms: PointerPathRandoms) =>
  Effect.runSync(pointerPathNative(from, to, randoms));

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-pointer-path-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-browser-snapshot.exe" : "openbot-browser-snapshot",
);

function isFile(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

mkdirSync(OUT, { recursive: true });
if (!isFile(BINARY)) {
  const built = spawnSync(
    "cargo",
    [
      "build",
      "--release",
      "--manifest-path",
      resolve(import.meta.dirname, "../native/Cargo.toml"),
      "-p",
      "openbot-browser-snapshot",
    ],
    { stdio: "inherit" },
  );
  if (built.status !== 0) throw new Error("The browser snapshot binary did not build.");
}

interface Case {
  readonly name: string;
  readonly from: PointerPoint | undefined;
  readonly to: PointerPoint;
  readonly randoms: PointerPathRandoms;
}

const cases: Case[] = [
  { name: "no from", from: undefined, to: { x: 100, y: 50 }, randoms: { angle: 1, length: 30, bend: 0.05 } },
  {
    name: "tiny distance",
    from: { x: 10, y: 10 },
    to: { x: 11, y: 10 },
    randoms: { angle: 0, length: 24, bend: -0.1 },
  },
  { name: "distance two", from: { x: 10, y: 10 }, to: { x: 12, y: 10 }, randoms: { angle: 2, length: 40, bend: 0.1 } },
  {
    name: "long distance",
    from: { x: 0, y: 0 },
    to: { x: 400, y: 300 },
    randoms: { angle: 3, length: 48, bend: -0.07 },
  },
  { name: "normal move", from: { x: 0, y: 0 }, to: { x: 100, y: 80 }, randoms: { angle: 0.5, length: 30, bend: 0.09 } },
  {
    name: "to origin clamps",
    from: { x: 50, y: 50 },
    to: { x: 0, y: 0 },
    randoms: { angle: 1.2, length: 30, bend: 0.1 },
  },
  { name: "zero bend", from: { x: 20, y: 90 }, to: { x: 120, y: 30 }, randoms: { angle: 0, length: 24, bend: 0 } },
  {
    name: "fractional target",
    from: { x: 1.5, y: 2.25 },
    to: { x: 77.77, y: 33.33 },
    randoms: { angle: 2.1, length: 31.5, bend: -0.04 },
  },
];

const results: { name: string; mode: string }[] = [];

async function runCase(entry: Case, mode: "native" | "fallback"): Promise<void> {
  const expected = pointerPath(entry.from, entry.to, entry.randoms);
  const actual = await Effect.runPromise(pointerPathNative(entry.from, entry.to, entry.randoms));
  assert.deepEqual(actual, expected, `${entry.name}: path`);
  results.push({ name: entry.name, mode });
}

for (const entry of cases) await runCase(entry, "native");

process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED = "1";
for (const entry of cases) await runCase(entry, "fallback");
delete process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED;

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-pointer-path-native-e2e: ${results.length} case runs passed\n`);
