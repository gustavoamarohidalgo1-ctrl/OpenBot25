import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { routineFlowConnectProblemNative, routineFlowDepthsNative } from "../src/backend/routine-flow-graph-native";
import type { RoutineFlowConnectProblem } from "../src/backend/routine-flows/routine-flow-graph-types";
import { RoutineFlowStore } from "../src/backend/routine-flows/routine-flow-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/routine-flow-graph-parity-e2e");
const CHILD_ENV = "ROUTINE_FLOW_GRAPH_PARITY_CHILD";
const NOW = "2026-01-01T00:00:00.000Z";

interface FlowLink {
  readonly fromAgentId: string;
  readonly toAgentId: string;
}

function link(fromAgentId: string, toAgentId: string): FlowLink {
  return { fromAgentId, toAgentId };
}

function libraryFile():
  | "openbot_routine_flow_graph.dll"
  | "libopenbot_routine_flow_graph.dylib"
  | "libopenbot_routine_flow_graph.so" {
  if (process.platform === "win32") return "openbot_routine_flow_graph.dll";
  if (process.platform === "darwin") return "libopenbot_routine_flow_graph.dylib";
  return "libopenbot_routine_flow_graph.so";
}

interface GraphCase {
  readonly name: string;
  readonly owner: string;
  readonly links: readonly FlowLink[];
}

const GRAPHS: readonly GraphCase[] = [
  { name: "empty", owner: "owner", links: [] },
  { name: "single", owner: "owner", links: [link("owner", "a")] },
  {
    name: "chain",
    owner: "owner",
    links: [link("owner", "a"), link("a", "b"), link("b", "c"), link("c", "d")],
  },
  {
    name: "diamond",
    owner: "owner",
    links: [link("owner", "a"), link("owner", "b"), link("a", "c"), link("b", "c"), link("c", "d")],
  },
  {
    name: "depth-improvement-requeue",
    owner: "owner",
    links: [
      link("owner", "a"),
      link("a", "b"),
      link("b", "c"),
      link("c", "target"),
      link("owner", "shortcut"),
      link("shortcut", "target"),
    ],
  },
  {
    name: "depth-improvement-late-shortcut",
    owner: "owner",
    links: [
      link("owner", "a"),
      link("a", "b"),
      link("b", "c"),
      link("c", "target"),
      link("a", "shortcut"),
      link("shortcut", "target"),
    ],
  },
  {
    name: "duplicate-edges",
    owner: "owner",
    links: [link("owner", "a"), link("owner", "a"), link("a", "b"), link("a", "b")],
  },
  {
    name: "self-loop-disconnected",
    owner: "owner",
    links: [link("owner", "a"), link("x", "x"), link("a", "b")],
  },
  {
    name: "disconnected-component",
    owner: "owner",
    links: [link("owner", "a"), link("x", "y"), link("y", "z")],
  },
  {
    name: "owner-self-loop-input",
    owner: "owner",
    links: [link("owner", "a"), link("a", "b")],
  },
  {
    name: "wide-tree",
    owner: "owner",
    links: [
      link("owner", "a"),
      link("owner", "b"),
      link("owner", "c"),
      link("a", "d"),
      link("b", "e"),
      link("c", "f"),
      link("d", "g"),
      link("e", "g"),
      link("f", "g"),
    ],
  },
  {
    name: "deep-chain",
    owner: "owner",
    links: Array.from({ length: 60 }, (_, index) => link(index === 0 ? "owner" : `n${index - 1}`, `n${index}`)),
  },
  { name: "empty-string-ids", owner: "", links: [link("", "a"), link("a", "b")] },
];

interface ConnectCase {
  readonly name: string;
  readonly owner: string;
  readonly links: readonly FlowLink[];
  readonly from: string;
  readonly to: string;
  readonly expected: RoutineFlowConnectProblem | null;
}

const BASE = [link("owner", "a"), link("a", "b")];

const CONNECT_CASES: readonly ConnectCase[] = [
  { name: "valid", owner: "owner", links: BASE, from: "b", to: "c", expected: null },
  { name: "valid-from-owner", owner: "owner", links: BASE, from: "owner", to: "c", expected: null },
  { name: "same-agent", owner: "owner", links: BASE, from: "a", to: "a", expected: "same-agent" },
  {
    name: "same-agent-precedence-over-into-owner",
    owner: "owner",
    links: BASE,
    from: "owner",
    to: "owner",
    expected: "same-agent",
  },
  { name: "into-owner", owner: "owner", links: BASE, from: "a", to: "owner", expected: "into-owner" },
  {
    name: "into-owner-precedence-over-not-on-path",
    owner: "owner",
    links: BASE,
    from: "ghost",
    to: "owner",
    expected: "into-owner",
  },
  {
    name: "not-on-path-unknown-from",
    owner: "owner",
    links: BASE,
    from: "ghost",
    to: "c",
    expected: "not-on-path",
  },
  {
    name: "not-on-path-disconnected-from",
    owner: "owner",
    links: [...BASE, link("x", "y")],
    from: "x",
    to: "c",
    expected: "not-on-path",
  },
  { name: "duplicate", owner: "owner", links: BASE, from: "a", to: "b", expected: "duplicate" },
  {
    name: "duplicate-owner-link",
    owner: "owner",
    links: BASE,
    from: "owner",
    to: "a",
    expected: "duplicate",
  },
  { name: "cycle", owner: "owner", links: BASE, from: "b", to: "a", expected: "cycle" },
  {
    name: "cycle-to-owner-path",
    owner: "owner",
    links: BASE,
    from: "b",
    to: "owner",
    expected: "into-owner",
  },
  {
    name: "cycle-long-chain",
    owner: "owner",
    links: [link("owner", "a"), link("a", "b"), link("b", "c"), link("c", "d")],
    from: "d",
    to: "b",
    expected: "cycle",
  },
  {
    name: "empty-links-from-owner",
    owner: "owner",
    links: [],
    from: "owner",
    to: "a",
    expected: null,
  },
  {
    name: "empty-links-unknown-from",
    owner: "owner",
    links: [],
    from: "ghost",
    to: "a",
    expected: "not-on-path",
  },
];

const EXPECTED_DEPTHS: Readonly<Record<string, readonly (readonly [string, number])[]>> = {
  empty: [["owner", 0]],
  single: [["owner", 0], ["a", 1]],
  chain: [["owner", 0], ["a", 1], ["b", 2], ["c", 3], ["d", 4]],
  diamond: [["owner", 0], ["a", 1], ["b", 1], ["c", 2], ["d", 3]],
  "depth-improvement-requeue": [["owner", 0], ["a", 1], ["shortcut", 1], ["b", 2], ["target", 4], ["c", 3]],
  "depth-improvement-late-shortcut": [["owner", 0], ["a", 1], ["b", 2], ["shortcut", 2], ["c", 3], ["target", 4]],
  "duplicate-edges": [["owner", 0], ["a", 1], ["b", 2]],
  "self-loop-disconnected": [["owner", 0], ["a", 1], ["b", 2]],
  "disconnected-component": [["owner", 0], ["a", 1]],
  "owner-self-loop-input": [["owner", 0], ["a", 1], ["b", 2]],
  "wide-tree": [["owner", 0], ["a", 1], ["b", 1], ["c", 1], ["d", 2], ["e", 2], ["f", 2], ["g", 3]],
  "deep-chain": [["owner", 0], ...Array.from({ length: 60 }, (_, index): [string, number] => [`n${index}`, index + 1])],
  "empty-string-ids": [["", 0], ["a", 1], ["b", 2]],
};

const EXPECTED_TEXT: Record<string, string> = {
  "same-agent": sourceText("error.backend.routineFlowSameAgent"),
  "into-owner": sourceText("error.backend.routineFlowIntoOwner"),
  "not-on-path": sourceText("error.backend.routineFlowNotOnPath"),
  duplicate: sourceText("error.backend.routineFlowDuplicate"),
  cycle: sourceText("error.backend.routineFlowCycle"),
};

interface Phase2Result {
  readonly name: string;
  readonly code: string;
  readonly message: string | null;
  readonly link: unknown;
  readonly linkCount: number;
}

async function runChildPhase2(): Promise<void> {
  const root = await mkdtemp(join(tmpdir(), "openbot-routine-flow-graph-parity-"));
  const database = new OpenBotDatabase(join(root, "profile"));
  const results: Phase2Result[] = [];
  try {
    await runCauseEffect(database.initialize());
    let nextId = 0;
    const store = new RoutineFlowStore({
      database,
      createId: () => {
        nextId += 1;
        return `created-${nextId}`;
      },
    });
    const seed = (routineId: string, links: readonly FlowLink[]): void => {
      database.connection
        .prepare(
          `INSERT INTO projection_agent_routines (routine_id, agent_id, name, instruction, active, timezone, created_at,
           updated_at, last_event_sequence) VALUES (?, 'owner', 'Parity routine', 'Check.', 1, 'UTC', ?, ?, 1)`,
        )
        .run(routineId, NOW, NOW);
      for (const [index, entry] of links.entries()) {
        database.connection
          .prepare(
            `INSERT INTO routine_flow_links (link_id, routine_id, from_agent_id, to_agent_id, instruction, created_at)
             VALUES (?, ?, ?, ?, '', ?)`,
          )
          .run(`seed-${routineId}-${index}`, routineId, entry.fromAgentId, entry.toAgentId, NOW);
      }
    };
    const attempt = (
      name: string,
      code: string,
      routineId: string,
      seeded: readonly FlowLink[],
      fromAgentId: string,
      toAgentId: string,
    ): void => {
      seed(routineId, seeded);
      let message: string | null = null;
      let created: unknown = null;
      try {
        created = store.createLink("owner", { routineId, fromAgentId, toAgentId, instruction: "  Do it.  " }, NOW);
      } catch (error) {
        message = error instanceof Error ? error.message : String(error);
      }
      results.push({ name, code, message, link: created, linkCount: store.linksForRoutines([routineId]).length });
    };
    attempt("same-agent", "same-agent", "r-same", [], "a", "a");
    attempt("into-owner", "into-owner", "r-into", [link("owner", "a")], "a", "owner");
    attempt("not-on-path", "not-on-path", "r-path", [link("owner", "a")], "ghost", "b");
    attempt("duplicate", "duplicate", "r-duplicate", BASE, "a", "b");
    attempt("cycle", "cycle", "r-cycle", BASE, "b", "a");
    attempt("valid", "null", "r-valid", [link("owner", "a")], "a", "b");
    process.stdout.write(`${JSON.stringify({ results })}\n`);
  } finally {
    database.close();
    await rm(root, { recursive: true, force: true });
  }
}

function runPhase2Child(disabledMode: boolean): Phase2Result[] {
  const env: NodeJS.ProcessEnv = { ...process.env, [CHILD_ENV]: "1" };
  if (disabledMode) {
    env.OPENBOT_ROUTINE_FLOW_GRAPH_DISABLED = "1";
  } else {
    delete env.OPENBOT_ROUTINE_FLOW_GRAPH_DISABLED;
  }
  const child = spawnSync(process.execPath, [resolve(import.meta.dirname, "routine-flow-graph-parity-e2e.ts")], {
    env,
    encoding: "utf8",
    timeout: 120_000,
  });
  assert.equal(child.status, 0, `phase 2 child (${disabledMode ? "disabled" : "native"}) failed: ${child.stderr}`);
  const lines = child.stdout.trim().split("\n").filter(Boolean);
  const last = lines.at(-1);
  assert.ok(last, "phase 2 child produced no output");
  const parsed = JSON.parse(last);
  assert.ok(isDynamicRecord(parsed) && Array.isArray(parsed.results), "phase 2 child output shape");
  return parsed.results.map((entry) => {
    assert.ok(
      isDynamicRecord(entry) &&
        typeof entry.name === "string" &&
        typeof entry.code === "string" &&
        (entry.message === null || typeof entry.message === "string") &&
        typeof entry.linkCount === "number" &&
        "link" in entry,
      "phase 2 child result shape",
    );
    return {
      name: entry.name,
      code: entry.code,
      message: entry.message,
      link: entry.link,
      linkCount: entry.linkCount,
    };
  });
}

async function main(): Promise<void> {
  if (process.env[CHILD_ENV] === "1") {
    await runChildPhase2();
    return;
  }
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_ROUTINE_FLOW_GRAPH_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `routine flow graph library not found at ${libraryPath}`);

  const cases: string[] = [];
  for (const graph of GRAPHS) {
    const actual = [...routineFlowDepthsNative(graph.owner, graph.links).entries()];
    assert.deepEqual(actual, EXPECTED_DEPTHS[graph.name], `${graph.name} depths differ`);
    cases.push(`depths:${graph.name}`);
  }
  for (const entry of CONNECT_CASES) {
    const actual = routineFlowConnectProblemNative(entry.owner, entry.links, entry.from, entry.to);
    assert.equal(actual, entry.expected, `${entry.name} connectProblem differs`);
    cases.push(`connectProblem:${entry.name}`);
  }

  const unicodeLinks = [link("owner", "café"), link("café", "b")];
  assert.deepEqual(
    [...routineFlowDepthsNative("owner", unicodeLinks).entries()],
    [
      ["owner", 0],
      ["café", 1],
      ["b", 2],
    ],
    "unicode depths differ",
  );
  cases.push("depths:unicode");
  assert.equal(routineFlowConnectProblemNative("owner", unicodeLinks, "café", "c"), null, "unicode connectProblem differs");
  cases.push("connectProblem:unicode");

  const nativeResults = runPhase2Child(false);
  cases.push("phase2:native");
  const disabledResults = runPhase2Child(true);
  cases.push("phase2:disabled");
  assert.deepEqual(disabledResults, nativeResults, "phase 2 native and disabled results differ");
  for (const result of nativeResults) {
    if (result.code === "null") {
      assert.equal(result.message, null, `${result.name} unexpected error`);
      assert.ok(result.link !== null && typeof result.link === "object", `${result.name} missing link`);
      continue;
    }
    assert.equal(result.message, EXPECTED_TEXT[result.code], `${result.name} error text`);
  }

  const report = { ok: true, libraryPath, cases, scenariosEqual: true };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, scenariosEqual: true, cases })}\n`);
  process.exit(0);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
