import { createHash } from "node:crypto";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import type { BrowserSnapshot } from "@openbot/contracts/ipc";
import { boundSerializedSnapshot } from "../src/backend/browser-cdp-snapshot";

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-snapshot-bound-native-e2e");
const BINARY = resolve(
  import.meta.dirname,
  "../native/target/release",
  process.platform === "win32" ? "openbot-browser-snapshot.exe" : "openbot-browser-snapshot",
);
const LIMIT = 128 * 1024;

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

function snapshot(overrides: Partial<BrowserSnapshot> = {}): BrowserSnapshot {
  return {
    tabId: "tab-1",
    revision: 1,
    title: "Page",
    url: "https://example.test/",
    loading: false,
    viewport: { mode: "fill", width: 800, height: 600, deviceScaleFactor: 1, preset: null },
    text: "",
    elements: [],
    truncated: false,
    focus: null,
    diagnostics: [],
    actions: [],
    ...overrides,
  };
}

function clone(value: BrowserSnapshot): BrowserSnapshot {
  return structuredClone(value);
}

function element(name: string, index: number): BrowserSnapshot["elements"][number] {
  return {
    ref: `e1:n${index}`,
    role: "button",
    name,
    description: "",
    tag: "button",
    value: null,
    states: [],
    disabled: false,
    bounds: null,
    frame: null,
  };
}

interface Case {
  readonly name: string;
  readonly make: () => BrowserSnapshot;
}

const cases: Case[] = [
  { name: "under limit", make: () => snapshot({ text: "hello", elements: [element("Go", 1)] }) },
  { name: "huge text", make: () => snapshot({ text: "a".repeat(300_000) }) },
  {
    name: "text then elements",
    make: () =>
      snapshot({
        text: "b".repeat(100_000),
        elements: Array.from({ length: 200 }, (_unused, index) => element("x".repeat(2_000), index)),
      }),
  },
  {
    name: "elements only",
    make: () =>
      snapshot({
        elements: Array.from({ length: 200 }, (_unused, index) => element("y".repeat(2_000), index)),
      }),
  },
  {
    name: "diagnostics then actions",
    make: () =>
      snapshot({
        diagnostics: Array.from({ length: 60 }, () => ({
          timestamp: "t",
          kind: "network" as const,
          level: "info" as const,
          message: "d".repeat(4_000),
        })),
        actions: Array.from({ length: 60 }, () => ({
          timestamp: "t",
          action: "click",
          outcome: "success" as const,
          target: "a".repeat(4_000),
        })),
      }),
  },
  { name: "exceeds limit", make: () => snapshot({ title: "t".repeat(200_000) }) },
  { name: "unicode text", make: () => snapshot({ text: "é😀".repeat(60_000) }) },
];

const EXPECTED: Readonly<Record<string, string>> = {
  "under limit": "34f6b261feb1c0d1a58a2c88a196a424aa7836476853f7755976d041d2dd7087",
  "huge text": "7b0707876ef5a56e7cb3532ff8ccfccc4e0e0385a28327a0e6b0d3fa19c3e1da",
  "text then elements": "a68e0009db6b67064940878c3f9d3e6b85c6c022547c2d7a9b388f57cdc4ceda",
  "elements only": "3f7c6626204219e4e9fb7a5d992092cca832a5b5fc717609ec7c4556189ef57b",
  "diagnostics then actions": "093d858d4b458218151a4e054b6f8c083699183fe5d3592e4d2654d3c0de2886",
  "exceeds limit": "Browser snapshot exceeds its serialized size limit.",
  "unicode text": "7ea907ccc4d1d9cc13e5993a87900d8cf597bd5ab7cb08d943fed73dc493f52e"
};

const results: { name: string; mode: string }[] = [];

function bound(input: BrowserSnapshot): { ok: true; value: BrowserSnapshot } | { ok: false; error: string } {
  const value = clone(input);
  try {
    boundSerializedSnapshot(value);
    return { ok: true, value };
  } catch (cause) {
    return { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  }
}

function fingerprint(outcome: ReturnType<typeof bound>): string {
  if (!outcome.ok) return outcome.error;
  return createHash("sha256").update(JSON.stringify(outcome.value)).digest("hex");
}

for (const entry of cases) {
  const outcome = bound(entry.make());
  if (outcome.ok) {
    assert.ok(Buffer.byteLength(JSON.stringify(outcome.value)) <= LIMIT, `${entry.name}: within limit`);
  }
  assert.equal(fingerprint(outcome), EXPECTED[entry.name], entry.name);
  results.push({ name: entry.name, mode: "native" });
}

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-snapshot-bound-native-e2e: ${results.length} case runs passed\n`);
