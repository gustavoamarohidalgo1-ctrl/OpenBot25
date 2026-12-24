import { snapshotReply } from "../src/backend/browser-snapshot-native";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { Effect } from "effect";

const keyedTextRunsNative = (text: string) =>
  Effect.sync(() => snapshotReply("snapshotKeyedText", "keyedTextRuns", { text }));

const keyedTextRuns = (text: string) => Effect.runSync(keyedTextRunsNative(text));

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-keyed-text-native-e2e");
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

const texts: readonly string[] = [
  "",
  "hello",
  "HELLO123",
  "héllo→",
  "→→ab→",
  "a b\tc\nd",
  "😀a😀b",
  "`-=[]\\;',./",
  "café→naïve",
  `${"é".repeat(200)}z`,
  "plain ASCII text with CAPS and symbols!@#",
  "→",
  " ",
];

const results: { name: string; mode: string }[] = [];

async function runCase(text: string, index: number, mode: "native" | "fallback"): Promise<void> {
  const expected = keyedTextRuns(text);
  const actual = await Effect.runPromise(keyedTextRunsNative(text));
  assert.deepEqual(actual, expected, `case ${index}: runs`);
  results.push({ name: `case-${index}`, mode });
}

for (const [index, text] of texts.entries()) await runCase(text, index, "native");

process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED = "1";
for (const [index, text] of texts.entries()) await runCase(text, index, "fallback");
delete process.env.OPENBOT_BROWSER_SNAPSHOT_DISABLED;

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-keyed-text-native-e2e: ${results.length} case runs passed\n`);
