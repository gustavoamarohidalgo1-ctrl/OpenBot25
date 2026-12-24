import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import type { BrowserElement, BrowserSnapshot } from "@openbot/contracts/ipc";
import type { DeliveredSnapshot, SnapshotReader } from "../src/backend/browser-snapshot-delivery";
import { deliverSnapshot } from "../src/backend/browser-snapshot-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-snapshot-native-e2e");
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

function element(overrides: Partial<BrowserElement> = {}): BrowserElement {
  return {
    ref: "e1:n1",
    role: "button",
    name: "Go",
    description: "",
    tag: "button",
    value: null,
    states: [],
    disabled: false,
    bounds: null,
    frame: null,
    ...overrides,
  };
}

function snapshot(overrides: Partial<BrowserSnapshot> = {}): BrowserSnapshot {
  return {
    tabId: "tab-1",
    revision: 2,
    title: "Page",
    url: "https://example.test/",
    loading: false,
    viewport: { mode: "fill", width: 800, height: 600, deviceScaleFactor: 1, preset: null },
    text: "hello world",
    elements: [element()],
    truncated: false,
    focus: null,
    diagnostics: [],
    actions: [],
    ...overrides,
  };
}

function delivered(overrides: Partial<DeliveredSnapshot> = {}): DeliveredSnapshot {
  return {
    threadId: "thread-1",
    turnId: "turn-1",
    revision: 1,
    url: "https://example.test/",
    elements: new Map(),
    text: "hello world",
    ...overrides,
  };
}

const reader: SnapshotReader = { threadId: "thread-1", turnId: "turn-1", full: false };

interface Case {
  readonly name: string;
  readonly snapshot: BrowserSnapshot;
  readonly previous?: DeliveredSnapshot;
  readonly reader?: SnapshotReader;
  readonly floor?: number | null;
  readonly current?: (ref: string) => boolean;
}

const many = (count: number, prefix: string): BrowserElement[] =>
  Array.from({ length: count }, (_unused, index) => element({ ref: `${prefix}:n${index}`, name: `Item ${index}` }));

function previousWithBodies(count: number): DeliveredSnapshot {
  const elements = new Map<string, { ref: string; body: string }>();
  many(count, "e1").forEach((entry, index) => {
    const { payload } = deliverSnapshot(snapshot({ elements: [entry] }), undefined, reader, null, () => true);
    if (!("elements" in payload)) throw new Error("The full snapshot payload has no elements.");
    const line = payload.elements[0];
    if (typeof line !== "string") throw new Error("The full snapshot payload line is not text.");
    elements.set(`n${index}`, { ref: `e0:n${index}`, body: line.slice(entry.ref.length + 1) });
  });
  return delivered({
    text: "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima",
    elements,
  });
}

const cases: Case[] = [
  { name: "full reader", snapshot: snapshot(), reader: { ...reader, full: true } },
  { name: "no previous", snapshot: snapshot() },
  {
    name: "url mismatch",
    snapshot: snapshot(),
    previous: delivered({ url: "https://other.test/" }),
    floor: 0,
  },
  {
    name: "base revision not older",
    snapshot: snapshot(),
    previous: delivered({ revision: 2 }),
    floor: 0,
  },
  {
    name: "reference floor after base",
    snapshot: snapshot(),
    previous: delivered(),
    floor: 5,
  },
  {
    name: "added removed unchanged",
    snapshot: snapshot({
      elements: [element({ ref: "e1:n1", name: "Same" }), element({ ref: "e1:n2", name: "New" })],
    }),
    previous: delivered({
      elements: new Map([
        ["n1", { ref: "e0:n1", body: 'button "Same"' }],
        ["n9", { ref: "e0:n9", body: 'button "Gone"' }],
      ]),
    }),
    floor: 0,
  },
  {
    name: "changed body and stale reference",
    snapshot: snapshot({
      elements: [element({ ref: "e1:n1", name: "Changed" }), element({ ref: "e1:n2", name: "Same" })],
    }),
    previous: delivered({
      elements: new Map([
        ["n1", { ref: "e0:n1", body: 'button "Same"' }],
        ["n2", { ref: "e0:n2", body: 'button "Same"' }],
      ]),
    }),
    floor: 0,
    current: (ref) => ref !== "e0:n2",
  },
  {
    name: "element tokens",
    snapshot: snapshot({
      elements: [
        element({
          ref: "plainref",
          role: null,
          name: 'Quote " and \\ slash\nnewline é😀',
          tag: "section",
          value: "v1",
          description: "details",
          states: ["disabled", "focused"],
          bounds: { x: 1, y: 2.5, width: 30, height: 40 },
          frame: { id: "frame-1", url: "https://frame.test/" },
        }),
        element({ ref: "e1:n2", role: "textbox", tag: "div", name: "Field" }),
      ],
    }),
  },
  {
    name: "text edit with context",
    snapshot: snapshot({
      text: "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo mike",
      elements: many(40, "e1"),
    }),
    previous: previousWithBodies(40),
    floor: 0,
  },
  {
    name: "text rewritten",
    snapshot: snapshot({
      text: "completely different words now appear here instead",
      elements: many(40, "e1"),
    }),
    previous: previousWithBodies(40),
    floor: 0,
  },
  {
    name: "empty elements and text",
    snapshot: snapshot({ text: "", elements: [] }),
    previous: delivered({ text: "was here", elements: new Map([["n1", { ref: "e0:n1", body: "x" }]]) }),
    floor: 0,
  },
  {
    name: "unicode text edit",
    snapshot: snapshot({
      text: "café 😀 résumé naïve façade señor über cool journey ends well now",
      elements: many(40, "e1"),
    }),
    previous: { ...previousWithBodies(40), text: "café 😀 résumé naïve façade señor über cool journey ends badly now" },
    floor: 0,
  },
];

const results: { name: string; mode: string }[] = [];

const diffCases = new Set(["text edit with context", "text rewritten", "unicode text edit"]);

for (const entry of cases) {
  const { payload, delivered } = deliverSnapshot(
    entry.snapshot,
    entry.previous,
    entry.reader ?? reader,
    entry.floor ?? null,
    entry.current ?? (() => true),
  );
  assert.equal("diff" in payload, diffCases.has(entry.name), `${entry.name}: payload kind`);
  assert.equal(delivered.revision, entry.snapshot.revision, `${entry.name}: revision`);
  assert.equal(delivered.text, entry.snapshot.text, `${entry.name}: text`);
  assert.equal(delivered.elements.size, entry.snapshot.elements.length, `${entry.name}: elements`);
  results.push({ name: entry.name, mode: "native" });
}

const report = { cases: results.length, entries: results, binary: BINARY };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-snapshot-native-e2e: ${results.length} case runs passed\n`);
