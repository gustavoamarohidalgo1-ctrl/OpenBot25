import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ProviderSignInWaits } from "../src/backend/agent/provider-sign-in-waits";

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-sign-in-waits-native-e2e");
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

const noteCases = [
  { name: "no-current-wait", current: null, provider: "claude", expected: true },
  { name: "same-provider", current: "claude", provider: "claude", expected: false },
  { name: "different-provider", current: "claude", provider: "codex", expected: true },
] as const;

for (const entry of noteCases) {
  const waits = new ProviderSignInWaits(() => true);
  if (entry.current) waits.note("agent-1", entry.current);
  let emitted = false;
  waits.on("signInWait", () => {
    emitted = true;
  });
  waits.note("agent-1", entry.provider);
  record(`note:${entry.name}`, emitted === entry.expected, true);
}

interface ClearCase {
  readonly name: string;
  readonly entries: readonly { readonly agentId: string; readonly available: boolean }[];
  readonly exists: Readonly<Record<string, boolean>>;
  readonly expected: readonly string[];
  readonly expectedCalls: readonly string[];
}

const clearCases: ClearCase[] = [
  {
    name: "available-clears",
    entries: [{ agentId: "a1", available: true }],
    exists: { a1: true },
    expected: ["a1"],
    expectedCalls: [],
  },
  {
    name: "unavailable-existing-keeps",
    entries: [{ agentId: "a1", available: false }],
    exists: { a1: true },
    expected: [],
    expectedCalls: ["a1"],
  },
  {
    name: "unavailable-missing-clears",
    entries: [{ agentId: "a1", available: false }],
    exists: { a1: false },
    expected: ["a1"],
    expectedCalls: ["a1"],
  },
  {
    name: "mixed-keeps-entry-order",
    entries: [
      { agentId: "a1", available: false },
      { agentId: "a2", available: true },
      { agentId: "a3", available: false },
      { agentId: "a4", available: false },
    ],
    exists: { a1: true, a3: false, a4: true },
    expected: ["a2", "a3"],
    expectedCalls: ["a1", "a3", "a4"],
  },
  { name: "empty-entries", entries: [], exists: {}, expected: [], expectedCalls: [] },
  {
    name: "accent-missing-clears",
    entries: [{ agentId: "café-1 😀", available: false }],
    exists: { "café-1 😀": false },
    expected: ["café-1 😀"],
    expectedCalls: ["café-1 😀"],
  },
];

for (const entry of clearCases) {
  const calls: string[] = [];
  const waits = new ProviderSignInWaits((agentId) => {
    calls.push(agentId);
    return entry.exists[agentId] ?? false;
  });
  const noteAll = () => {
    for (const { agentId, available } of entry.entries) waits.note(agentId, available ? "claude" : "codex");
  };
  noteAll();
  waits.statusChanged({ providers: [{ id: "claude", state: "available", version: null, message: null }] });
  const cleared: string[] = [];
  waits.on("signInWait", (wait) => {
    cleared.push(wait.agentId);
  });
  noteAll();
  const pass =
    JSON.stringify(cleared) === JSON.stringify(entry.expected) &&
    JSON.stringify(calls) === JSON.stringify(entry.expectedCalls);
  record(`clear:${entry.name}`, pass, true);
}

{
  const store = new Set(["agent-1"]);
  const waits = new ProviderSignInWaits((agentId) => store.has(agentId));
  const events: string[] = [];
  waits.on("signInWait", (wait) => {
    events.push(`${wait.agentId}:${wait.provider}`);
  });
  waits.note("agent-1", "claude");
  waits.note("agent-1", "claude");
  waits.note("agent-1", "codex");
  waits.note("agent-2", "claude");
  record(
    "wired:note-emits-once-per-change",
    JSON.stringify(events) === JSON.stringify(["agent-1:claude", "agent-1:codex", "agent-2:claude"]),
    true,
  );
}

{
  const store = new Set(["agent-1", "agent-2"]);
  const waits = new ProviderSignInWaits((agentId) => store.has(agentId));
  const events: string[] = [];
  waits.on("signInWait", (wait) => {
    events.push(`${wait.agentId}:${wait.provider}`);
  });
  waits.note("agent-1", "claude");
  waits.note("agent-2", "codex");
  waits.note("agent-3", "grok");
  events.length = 0;
  waits.statusChanged({
    providers: [{ id: "claude", state: "available", version: null, message: null }],
  });
  waits.note("agent-1", "claude");
  waits.note("agent-2", "codex");
  waits.note("agent-3", "grok");
  record(
    "wired:status-clears-available-and-missing",
    JSON.stringify(events) === JSON.stringify(["agent-1:claude", "agent-3:grok"]),
    true,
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
  throw new Error(`${report.failed} provider sign-in waits case(s) differ. See ${join(outDir, "report.json")}`);
}
