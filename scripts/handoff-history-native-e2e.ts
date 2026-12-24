import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HANDOFF_END, HANDOFF_START } from "../src/backend/agent/delivery-content";
import { handoffHasHistory, unsentHandoff } from "../src/backend/agent/handoff-history";
import { nativeInlineAdapter } from "../src/backend/native-request";

const handoff = nativeInlineAdapter("agent/handoff-history", "openbot_native_handoff_history_v1");

const outDir = join(import.meta.dir, "..", ".openbot-build", "handoff-history-native-e2e");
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

const MARKER = "\n\n--- routine run in its own session (also in the conversation history) ---\n";
const NEW_CHAT_NOTE =
  "A new chat started. Messages from before it are not in your context. Do not bring them up yourself. When the user refers to earlier work, find it with openbot.history_search.";
const NEW_CHAT_ONLY = [HANDOFF_START, NEW_CHAT_NOTE].join("\n\n");
const constants = { start: HANDOFF_START, end: HANDOFF_END, marker: MARKER };

function packet(history: string, digests: string[] = []): string {
  return `${[history, ...digests].join(MARKER)}\n${`\n${HANDOFF_END}`}`;
}

const unsentCases: Array<{
  name: string;
  current: string;
  sent: string | undefined;
}> = [
  { name: "equal", current: packet("History", ["d1"]), sent: packet("History", ["d1"]) },
  { name: "sent-undefined-packet", current: packet("History", ["d1"]), sent: undefined },
  { name: "sent-undefined-plain", current: "plain text", sent: undefined },
  { name: "current-not-packet", current: "plain text", sent: packet("History", ["d1"]) },
  {
    name: "histories-differ",
    current: packet("History A", ["d1"]),
    sent: packet("History B", ["d1"])
  },
  {
    name: "extra-digest",
    current: packet("History", ["d1", "d2"]),
    sent: packet("History", ["d1"])
  },
  {
    name: "multiple-unsent",
    current: packet("History", ["d1", "d2", "d3"]),
    sent: packet("History", ["d1"])
  },
  {
    name: "no-new-digests",
    current: packet("History", ["d1"]),
    sent: packet("History", ["d1", "d2"])
  },
  {
    name: "digest-reordered",
    current: packet("History", ["d2", "d1"]),
    sent: packet("History", ["d1"])
  },
  {
    name: "duplicate-digests",
    current: packet("History", ["d1", "d1"]),
    sent: packet("History", [])
  },
  {
    name: "empty-digest",
    current: packet("History", [""]),
    sent: packet("History", [])
  },
  {
    name: "start-history",
    current: packet(HANDOFF_START, ["d1"]),
    sent: packet(HANDOFF_START, [])
  },
  {
    name: "sent-plain-start-history",
    current: packet(HANDOFF_START, ["d1"]),
    sent: "hello"
  },
  {
    name: "wrong-start",
    current: `Other history\n\n${HANDOFF_END}`,
    sent: packet("History", [])
  },
  {
    name: "missing-packet-end",
    current: `${HANDOFF_START}\n\nbody without end`,
    sent: packet(HANDOFF_START, [])
  },
  {
    name: "trailing-after-end",
    current: `${packet("History", ["d1"])}  `,
    sent: packet("History", [])
  },
  {
    name: "nonascii",
    current: packet("History", ["café digest"]),
    sent: packet("History", [])
  },
];

for (const entry of unsentCases) {
  const expected = unsentHandoff(entry.current, entry.sent);
  const actual = unsentHandoff(entry.current, entry.sent);
  const native = handoff.select(
    "nullableText",
    { op: "unsentHandoff", current: entry.current, sent: entry.sent ?? null, constants },
    "result",
  );
  record(
    `unsent:${entry.name}`,
    same(actual, expected) && same(native, expected ?? null),
    native !== undefined,
  );
}

const historyCases: Array<{ name: string; handoff: string }> = [
  { name: "start-only", handoff: packet(HANDOFF_START, []) },
  { name: "real-history", handoff: packet("Real history", []) },
  { name: "new-chat-only", handoff: packet(NEW_CHAT_ONLY, []) },
  { name: "new-chat-with-digest", handoff: packet(NEW_CHAT_ONLY, ["d1"]) },
  { name: "plain-text", handoff: "plain text" },
  { name: "empty", handoff: "" },
  { name: "trailing-after-end", handoff: `${packet("Real history", [])}  ` },
  {
    name: "trailing-ws-inside",
    handoff: `Real history   \n\n${HANDOFF_END}`
  },
  {
    name: "digests-present",
    handoff: packet("Real history", ["d1", "d2"])
  },
  {
    name: "nonascii",
    handoff: packet("Café history", [])
  },
];

for (const entry of historyCases) {
  const expected = handoffHasHistory(entry.handoff);
  const actual = handoffHasHistory(entry.handoff);
  const native = handoff.api.handoffHasHistory(entry.handoff, NEW_CHAT_ONLY, constants);
  record(
    `has-history:${entry.name}`,
    actual === expected && native === expected,
    native !== undefined,
  );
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
  throw new Error(`${report.failed} handoff history case(s) differ. See ${join(outDir, "report.json")}`);
}
