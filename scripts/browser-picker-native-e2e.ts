import { BROWSER_ELEMENT_NOTE_LIMITS } from "@openbot/contracts/ipc";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";

const decodePickerEvents = (value: unknown) =>
  snapshotReply("snapshotPickerEvents", "decodePickerEvents", {
    value: value ?? null,
    limits: BROWSER_ELEMENT_NOTE_LIMITS,
  });

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-picker-native-e2e");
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

function note(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    id: "note-1",
    text: "hello",
    label: "Label",
    selector: "#main",
    html: "<p>x</p>",
    elementText: "Hello",
    source: "page",
    ...overrides,
  };
}

interface Case {
  readonly name: string;
  readonly value: unknown;
}

const cases: Case[] = [
  {
    name: "mixed valid",
    value: [{ kind: "stop" }, { kind: "remove", id: "note-9" }, { kind: "save", note: note() }],
  },
  {
    name: "invalid entries dropped",
    value: [
      null,
      42,
      "x",
      { kind: "bogus" },
      { kind: "remove", id: "ABC" },
      { kind: "remove", id: "a_b" },
      { kind: "remove", id: "" },
      { kind: "remove", id: "x".repeat(65) },
      { kind: "remove", id: 7 },
      { kind: "save" },
      { kind: "save", note: note({ id: "Bad Id" }) },
      { kind: "save", note: note({ text: "   " }) },
      { kind: "save", note: note({ text: 5 }) },
      { kind: "save", note: { id: "note-2", text: "hi" } },
      { kind: "stop" },
    ],
  },
  {
    name: "limits and bounds",
    value: [
      {
        kind: "save",
        note: note({
          text: `  ${"t".repeat(2_500)}  `,
          label: "l".repeat(250),
          selector: "s".repeat(1_500),
          html: "h".repeat(1_500),
          elementText: "e".repeat(600),
          source: "u".repeat(600),
        }),
      },
    ],
  },
  {
    name: "non-string optionals become empty",
    value: [{ kind: "save", note: note({ label: 9, html: null, elementText: undefined, source: false }) }],
  },
  { name: "unicode over limit", value: [{ kind: "save", note: note({ text: "é".repeat(2_100) }) }] },
  { name: "entry cap", value: Array.from({ length: 101 }, () => ({ kind: "stop" })) },
  { name: "empty array", value: [] },
  { name: "null value", value: null },
  { name: "string value", value: "nope" },
  { name: "object value", value: { kind: "stop" } },
  { name: "number value", value: 42 },
];

const decoded: Record<string, unknown> = {
  "mixed valid": [{ kind: "stop" }, { kind: "remove", id: "note-9" }, { kind: "save", note: note() }],
  "invalid entries dropped": [{ kind: "stop" }],
  "non-string optionals become empty": [
    { kind: "save", note: note({ label: "", html: "", elementText: "", source: "" }) },
  ],
  "entry cap": Array.from({ length: 100 }, () => ({ kind: "stop" })),
  "empty array": [],
};
const bounded = new Set(["limits and bounds", "unicode over limit"]);
const results: { name: string; mode: string }[] = [];

for (const entry of cases) {
  const events = decodePickerEvents(entry.value);
  if (bounded.has(entry.name)) {
    const saved = events?.[0];
    assert.equal(saved?.kind, "save", `${entry.name}: kind`);
    assert.equal(saved.note.text.length, BROWSER_ELEMENT_NOTE_LIMITS.text, `${entry.name}: text length`);
  } else {
    assert.deepEqual(events, decoded[entry.name] ?? null, `${entry.name}: events`);
  }
  results.push({ name: entry.name, mode: "native" });
}

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-picker-native-e2e: ${results.length} case runs passed\n`);
