import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { BrowserElement } from "@openbot/contracts/ipc";
import { z } from "zod";
import { bridgeValue } from "../src/backend/rust-backend";

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-unchanged-native-e2e");
mkdirSync(OUT, { recursive: true });
const nativeInstance = z.object({ instance: z.number() });
const nativeTarget = z.object({ unchangedSince: z.number() });

function element(overrides: Partial<BrowserElement> = {}): BrowserElement {
  return {
    ref: "e2:n1",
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

interface PreviousEntry {
  readonly key: string;
  readonly element: BrowserElement;
  readonly unchangedSince?: number | undefined;
}

interface Case {
  readonly name: string;
  readonly records: readonly { ref: string; element: BrowserElement }[];
  readonly previous: readonly PreviousEntry[];
  readonly previousRevision: number | undefined;
  readonly revision: number;
}

function keyFor(previousRevision: number, ref: string): string {
  return `${previousRevision}${ref.slice(ref.indexOf(":"))}`;
}

const cases: Case[] = [
  {
    name: "no previous revision",
    records: [{ ref: "e2:n1", element: element() }],
    previous: [],
    previousRevision: undefined,
    revision: 9,
  },
  {
    name: "same element keeps since",
    records: [{ ref: "e2:n1", element: element() }],
    previous: [{ key: keyFor(5, "e2:n1"), element: element({ ref: "e1:n1" }), unchangedSince: 3 }],
    previousRevision: 5,
    revision: 9,
  },
  {
    name: "same element without since",
    records: [{ ref: "e2:n1", element: element() }],
    previous: [{ key: keyFor(5, "e2:n1"), element: element({ ref: "e1:n1" }) }],
    previousRevision: 5,
    revision: 9,
  },
  {
    name: "changed name resets",
    records: [{ ref: "e2:n1", element: element({ name: "Stop" }) }],
    previous: [{ key: keyFor(5, "e2:n1"), element: element({ ref: "e1:n1" }), unchangedSince: 3 }],
    previousRevision: 5,
    revision: 9,
  },
  {
    name: "changed bounds reset",
    records: [{ ref: "e2:n1", element: element({ bounds: { x: 1, y: 2, width: 3, height: 4 } }) }],
    previous: [{ key: keyFor(5, "e2:n1"), element: element({ ref: "e1:n1" }), unchangedSince: 3 }],
    previousRevision: 5,
    revision: 9,
  },
  {
    name: "missing previous entry",
    records: [{ ref: "e2:n9", element: element({ ref: "e2:n9" }) }],
    previous: [{ key: keyFor(5, "e2:n1"), element: element({ ref: "e1:n1" }), unchangedSince: 3 }],
    previousRevision: 5,
    revision: 9,
  },
  {
    name: "batch mixed",
    records: [
      { ref: "e2:n1", element: element() },
      { ref: "e2:n2", element: element({ ref: "e2:n2", name: "New" }) },
      { ref: "e2:n3", element: element({ ref: "e2:n3" }) },
    ],
    previous: [
      { key: keyFor(5, "e2:n1"), element: element({ ref: "e1:n1" }), unchangedSince: 2 },
      { key: keyFor(5, "e2:n2"), element: element({ ref: "e1:n2", name: "Old" }), unchangedSince: 2 },
    ],
    previousRevision: 5,
    revision: 9,
  },
  { name: "empty batch", records: [], previous: [], previousRevision: 5, revision: 9 },
];

const sameBody = ({ ref: _left, ...left }: BrowserElement, { ref: _right, ...right }: BrowserElement) =>
  isDeepStrictEqual(left, right);

function expectedFor(entry: Case): number[] {
  const previousRevision = entry.previousRevision;
  if (previousRevision === undefined) return entry.records.map(() => entry.revision);
  const previousByKey = new Map(entry.previous.map((previous) => [previous.key, previous]));
  return entry.records.map((record) => {
    const previous = previousByKey.get(keyFor(previousRevision, record.ref));
    if (!previous || !sameBody(previous.element, record.element)) return entry.revision;
    return previous.unchangedSince ?? previousRevision;
  });
}

const flow = (op: string, fields: object = {}) => bridgeValue({ op: `browserCdpFlow.${op}`, ...fields });

function unchangedSince(entry: Case): unknown[] {
  const instance = nativeInstance.parse(flow("create")).instance;
  const commit = (revision: number, records: readonly { ref: string; element: BrowserElement }[]) =>
    flow("snapshotCommit", { instance, revision, targets: records.map(({ ref, element }) => [ref, { ref, element }]) });
  const { previousRevision } = entry;
  if (previousRevision !== undefined) {
    const older = entry.previous.flatMap(({ key, element, unchangedSince: since }) =>
      since === undefined ? [] : [{ since, record: { ref: `${since}${key.slice(String(previousRevision).length)}`, element } }],
    );
    const [first] = older;
    if (first) commit(first.since, older.map(({ record }) => record));
    commit(previousRevision, entry.previous.map(({ key, element }) => ({ ref: key, element })));
  }
  const records = entry.records.map(({ ref, element }) => ({ ref: keyFor(entry.revision, ref), element }));
  commit(entry.revision, records);
  const since = records.map(({ ref }) => nativeTarget.parse(flow("referenceTarget", { instance, ref })).unchangedSince);
  flow("drop", { instance });
  return since;
}

const results = cases.map((entry) => {
  assert.deepEqual(unchangedSince(entry), expectedFor(entry), `${entry.name}: values`);
  return { name: entry.name };
});

const report = { cases: results.length, entries: results };
writeFileSync(resolve(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`browser-unchanged-native-e2e: ${results.length} case runs passed\n`);
