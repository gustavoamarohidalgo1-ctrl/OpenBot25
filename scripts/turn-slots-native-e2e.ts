import type { TurnSlotHeadSummary, TurnSlotOtherSummary } from "../src/backend/agent/turn-slots-native-types";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { QueueDelivery } from "@openbot/contracts/ipc";
import { TurnSlots } from "../src/backend/agent/turn-slots";
import type { TurnSlotsOptions } from "../src/backend/agent/turn-slots-types";
import { nativeDocument, nativeStringFilter, nativeAdapter } from "../src/backend/native-request";

const callNative = nativeAdapter("agent/turn-slots");
function headRequest(head: TurnSlotHeadSummary | null): {
    person: boolean;
    createdAt: string;
} | null { if (head === null)
    return null; return { person: head.person, createdAt: head.createdAt }; }
function turnSlotsMayStartNative(free: number, lane: string, head: TurnSlotHeadSummary, others: readonly TurnSlotOtherSummary[]): boolean | undefined { if (!Number.isInteger(free) || typeof lane !== "string")
    return undefined; if (typeof head.person !== "boolean" || typeof head.createdAt !== "string")
    return undefined; const requestOthers: Array<{
    lane: string;
    head: {
        person: boolean;
        createdAt: string;
    } | null;
}> = []; for (const other of others) {
    if (typeof other.lane !== "string")
        return undefined;
    if (other.head !== null && (typeof other.head.person !== "boolean" || typeof other.head.createdAt !== "string"))
        return undefined;
    requestOthers.push({ lane: other.lane, head: headRequest(other.head) });
} return callNative.api.mayStart(free, lane, headRequest(head), requestOthers); }

const outDir = join(import.meta.dir, "..", ".openbot-build", "turn-slots-native-e2e");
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

function head(person: boolean, createdAt: string): TurnSlotHeadSummary {
  return { person, createdAt };
}

function other(lane: string, value: TurnSlotHeadSummary | null): TurnSlotOtherSummary {
  return { lane, head: value };
}

const directCases: Array<{
  name: string;
  free: number;
  lane: string;
  head: TurnSlotHeadSummary;
  others: TurnSlotOtherSummary[];
  expected: boolean | undefined;
}> = [
  { name: "no-others", free: 1, lane: "b", head: head(false, "t2"), others: [], expected: true },
  {
    name: "ahead-person",
    free: 1,
    lane: "b",
    head: head(false, "t2"),
    others: [other("a", head(true, "t3"))],
    expected: false,
  },
  {
    name: "ahead-person-free2",
    free: 2,
    lane: "b",
    head: head(false, "t2"),
    others: [other("a", head(true, "t3"))],
    expected: true,
  },
  {
    name: "own-person-other-agent",
    free: 1,
    lane: "b",
    head: head(true, "t5"),
    others: [other("a", head(false, "t1"))],
    expected: true,
  },
  {
    name: "earlier-created",
    free: 1,
    lane: "b",
    head: head(false, "t2"),
    others: [other("a", head(false, "t1"))],
    expected: false,
  },
  {
    name: "later-created",
    free: 1,
    lane: "b",
    head: head(false, "t2"),
    others: [other("a", head(false, "t3"))],
    expected: true,
  },
  {
    name: "tie-lane-smaller",
    free: 1,
    lane: "b",
    head: head(false, "t1"),
    others: [other("a", head(false, "t1"))],
    expected: false,
  },
  {
    name: "tie-lane-larger",
    free: 1,
    lane: "b",
    head: head(false, "t1"),
    others: [other("c", head(false, "t1"))],
    expected: true,
  },
  {
    name: "null-head-other",
    free: 1,
    lane: "b",
    head: head(false, "t2"),
    others: [other("a", null)],
    expected: true,
  },
  {
    name: "multiple-free2",
    free: 2,
    lane: "c",
    head: head(false, "t9"),
    others: [other("a", head(true, "t8")), other("b", head(false, "t1")), other("d", head(false, "ta"))],
    expected: false,
  },
  {
    name: "multiple-free3",
    free: 3,
    lane: "c",
    head: head(false, "t9"),
    others: [other("a", head(true, "t8")), other("b", head(false, "t1")), other("d", head(false, "ta"))],
    expected: true,
  },
  { name: "free-zero", free: 0, lane: "b", head: head(false, "t2"), others: [], expected: false },
  { name: "free-negative", free: -1, lane: "b", head: head(false, "t2"), others: [], expected: false },
  { name: "fractional-free", free: 1.5, lane: "b", head: head(false, "t2"), others: [], expected: undefined },
  {
    name: "nonascii-lane",
    free: 1,
    lane: "café",
    head: head(false, "t2"),
    others: [],
    expected: undefined,
  },
];

for (const entry of directCases) {
  const native = turnSlotsMayStartNative(entry.free, entry.lane, entry.head, entry.others);
  record(`direct:${entry.name}`, native === entry.expected, native !== undefined);
}

function delivery(person: boolean, createdAt: string): QueueDelivery {
  return {
    id: "delivery-1",
    messageId: "message-1",
    recipientAgentId: "agent-1",
    sender: person ? { kind: "user" } : { kind: "agent", agentId: "agent-2" },
    text: "",
    attachments: [],
    replyToMessageId: null,
    status: "queued",
    position: null,
    turnId: null,
    error: null,
    createdAt,
  };
}

interface Counts {
  limit: number;
  lanes: number;
  running: string[];
  waiting: string[];
  head: string[];
}

interface Spec {
  limit: number | null;
  lanes: string[];
  running: ReadonlySet<string>;
  waiting: ReadonlySet<string>;
  heads: ReadonlyMap<string, QueueDelivery | null>;
}

function makeSlots(spec: Spec): { slots: TurnSlots; counts: Counts } {
  const counts: Counts = { limit: 0, lanes: 0, running: [], waiting: [], head: [] };
  const options: TurnSlotsOptions = {
    limit: () => {
      counts.limit += 1;
      return spec.limit;
    },
    lanes: () => {
      counts.lanes += 1;
      return spec.lanes;
    },
    isRunning: (lane) => {
      counts.running.push(lane);
      return spec.running.has(lane);
    },
    isWaiting: (lane) => {
      counts.waiting.push(lane);
      return spec.waiting.has(lane);
    },
    head: (lane) => {
      counts.head.push(lane);
      return spec.heads.get(lane) ?? null;
    },
  };
  return { slots: new TurnSlots(options), counts };
}

const scenarios: Array<{
  name: string;
  spec: Spec;
  run: (slots: TurnSlots) => boolean[];
  expected: boolean[];
  nativeExpected: boolean;
}> = [
  {
    name: "limit-null",
    spec: { limit: null, lanes: ["a"], running: new Set(), waiting: new Set(), heads: new Map() },
    run: (slots) => [slots.mayStart("a")],
    expected: [true],
    nativeExpected: false,
  },
  {
    name: "free-zero",
    spec: {
      limit: 1,
      lanes: ["a"],
      running: new Set(["a"]),
      waiting: new Set(["a"]),
      heads: new Map([["a", delivery(false, "t1")]]),
    },
    run: (slots) => [slots.mayStart("a")],
    expected: [false],
    nativeExpected: false,
  },
  {
    name: "no-own-head",
    spec: {
      limit: 2,
      lanes: ["a", "b"],
      running: new Set(),
      waiting: new Set(["a", "b"]),
      heads: new Map([
        ["a", null],
        ["b", delivery(false, "t1")],
      ]),
    },
    run: (slots) => [slots.mayStart("a")],
    expected: [true],
    nativeExpected: false,
  },
  {
    name: "person-ahead",
    spec: {
      limit: 1,
      lanes: ["a", "b"],
      running: new Set(),
      waiting: new Set(["a", "b"]),
      heads: new Map([
        ["a", delivery(true, "t2")],
        ["b", delivery(false, "t1")],
      ]),
    },
    run: (slots) => [slots.mayStart("b")],
    expected: [false],
    nativeExpected: true,
  },
  {
    name: "round-cache",
    spec: {
      limit: 3,
      lanes: ["a", "b"],
      running: new Set(),
      waiting: new Set(["a", "b"]),
      heads: new Map([
        ["a", delivery(false, "t1")],
        ["b", delivery(true, "t2")],
      ]),
    },
    run: (slots) => slots.round(() => [slots.mayStart("b"), slots.mayStart("a")]),
    expected: [true, true],
    nativeExpected: true,
  },
  {
    name: "outside-round-repeat",
    spec: {
      limit: 3,
      lanes: ["a", "b"],
      running: new Set(),
      waiting: new Set(["a", "b"]),
      heads: new Map([
        ["a", delivery(false, "t1")],
        ["b", delivery(true, "t2")],
      ]),
    },
    run: (slots) => [slots.mayStart("b"), slots.mayStart("a")],
    expected: [true, true],
    nativeExpected: true,
  },
  {
    name: "nonascii-lane",
    spec: {
      limit: 2,
      lanes: ["café", "b"],
      running: new Set(),
      waiting: new Set(["café", "b"]),
      heads: new Map([
        ["café", delivery(false, "t2")],
        ["b", delivery(false, "t1")],
      ]),
    },
    run: (slots) => [slots.mayStart("café")],
    expected: [true],
    nativeExpected: false,
  },
];

for (const entry of scenarios) {
  process.env.OPENBOT_TURN_SLOTS_DISABLED = "1";
  const expectedRun = makeSlots(entry.spec);
  const expectedResults = entry.run(expectedRun.slots);
  const expectedCounts = expectedRun.counts;
  delete process.env.OPENBOT_TURN_SLOTS_DISABLED;
  const actualRun = makeSlots(entry.spec);
  const actualResults = entry.run(actualRun.slots);
  record(
    `wired:${entry.name}`,
    same(actualResults, expectedResults) &&
      same(actualResults, entry.expected) &&
      same(actualRun.counts, expectedCounts),
    entry.nativeExpected,
  );
}

const personAheadSpec: Spec = {
  limit: 1,
  lanes: ["a", "b"],
  running: new Set(),
  waiting: new Set(["a", "b"]),
  heads: new Map([
    ["a", delivery(true, "t2")],
    ["b", delivery(false, "t1")],
  ]),
};
const candidates = [
  other("β", head(false, "t1")),
  other("α", head(false, "t1")),
  other("later", head(true, "t4")),
  other("first", head(true, "t2")),
];
const plan = nativeStringFilter("openbot_native_turn_slots_v1")(
  JSON.stringify({ op: "minimumSlots", running: 1, waiting: candidates }),
);
record("round:priority-and-utf8", same(nativeDocument("array", plan), [5, 4, 3, 2]), !!plan);
const largeSpec: Spec = {
  limit: 3,
  lanes: ["busy", "idle", "empty", ...candidates.map(({ lane }) => lane)],
  running: new Set(["busy"]),
  waiting: new Set(["empty", "α", "β", "later", "first"]),
  heads: new Map([
    ["β", delivery(false, "t1")],
    ["α", delivery(false, "t1")],
    ["later", delivery(true, "t4")],
    ["first", delivery(true, "t2")],
    ["outside", delivery(false, "t9")],
  ]),
};
const { slots, counts } = makeSlots(largeSpec);
const firstRound = slots.round(() => {
  const initial = ["β", "α", "first", "later", "empty", "outside"].map((lane) => slots.mayStart(lane));
  largeSpec.limit = 4;
  return [...initial, slots.round(() => slots.mayStart("α")), slots.mayStart("β")];
});
record("round:live-limit", same(firstRound, [false, false, true, true, true, false, true, false]), true);
record(
  "round:read-once",
  counts.lanes === 1 &&
    counts.running.length === largeSpec.lanes.length &&
    counts.head.length === 6 &&
    new Set(counts.head).size === counts.head.length &&
    !counts.head.includes("idle") &&
    !counts.waiting.includes("busy"),
  true,
);
largeSpec.running = new Set();
record("round:release", slots.round(() => slots.mayStart("β")) && counts.lanes === 2, true);
largeSpec.limit = 1;
const full = makeSlots({ ...largeSpec, running: new Set(["busy"]) });
record("round:full", !full.slots.round(() => full.slots.mayStart("first")) && !full.counts.head.length, false);
process.env.OPENBOT_TURN_SLOTS_DISABLED = "1";
const disabledSlots = makeSlots(personAheadSpec);
const disabledFacade = disabledSlots.slots.mayStart("b");
const disabledRound = disabledSlots.slots.round(() => [
  disabledSlots.slots.mayStart("b"),
  disabledSlots.slots.mayStart("a"),
]);
const disabledNative = turnSlotsMayStartNative(1, "b", head(false, "t1"), [other("a", head(true, "t2"))]);
delete process.env.OPENBOT_TURN_SLOTS_DISABLED;
record(
  "disabled:facade-fallback",
  !disabledFacade && same(disabledRound, [false, true]) && disabledNative === undefined,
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
  throw new Error(`${report.failed} turn slot case(s) differ. See ${join(outDir, "report.json")}`);
}
