import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import { runCauseEffect } from "../src/backend/effect-boundary";
import { OpenBotDatabase } from "../src/backend/openbot-database";
import { routineFlowDepthsNative } from "../src/backend/routine-flow-graph-native";
import { routineFlowStore } from "../src/backend/routine-flows/routine-flow-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/routine-flow-graph-parity-e2e");
const NOW = "2026-01-01T00:00:00.000Z";

interface FlowLink {
  readonly fromAgentId: string;
  readonly toAgentId: string;
}

function link(fromAgentId: string, toAgentId: string): FlowLink {
  return { fromAgentId, toAgentId };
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

type ConnectProblem = "same-agent" | "into-owner" | "not-on-path" | "duplicate" | "cycle";

interface ConnectCase {
  readonly name: string;
  readonly owner: string;
  readonly links: readonly FlowLink[];
  readonly from: string;
  readonly to: string;
  readonly expected: ConnectProblem | null;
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
    name: "unicode",
    owner: "owner",
    links: [link("owner", "café"), link("café", "b")],
    from: "café",
    to: "c",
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
  single: [
    ["owner", 0],
    ["a", 1],
  ],
  chain: [
    ["owner", 0],
    ["a", 1],
    ["b", 2],
    ["c", 3],
    ["d", 4],
  ],
  diamond: [
    ["owner", 0],
    ["a", 1],
    ["b", 1],
    ["c", 2],
    ["d", 3],
  ],
  "depth-improvement-requeue": [
    ["owner", 0],
    ["a", 1],
    ["shortcut", 1],
    ["b", 2],
    ["target", 4],
    ["c", 3],
  ],
  "depth-improvement-late-shortcut": [
    ["owner", 0],
    ["a", 1],
    ["b", 2],
    ["shortcut", 2],
    ["c", 3],
    ["target", 4],
  ],
  "duplicate-edges": [
    ["owner", 0],
    ["a", 1],
    ["b", 2],
  ],
  "self-loop-disconnected": [
    ["owner", 0],
    ["a", 1],
    ["b", 2],
  ],
  "disconnected-component": [
    ["owner", 0],
    ["a", 1],
  ],
  "owner-self-loop-input": [
    ["owner", 0],
    ["a", 1],
    ["b", 2],
  ],
  "wide-tree": [
    ["owner", 0],
    ["a", 1],
    ["b", 1],
    ["c", 1],
    ["d", 2],
    ["e", 2],
    ["f", 2],
    ["g", 3],
  ],
  "deep-chain": [["owner", 0], ...Array.from({ length: 60 }, (_, index): [string, number] => [`n${index}`, index + 1])],
  "empty-string-ids": [
    ["", 0],
    ["a", 1],
    ["b", 2],
  ],
};

const EXPECTED_TEXT: Record<ConnectProblem, string> = {
  "same-agent": sourceText("error.backend.routineFlowSameAgent"),
  "into-owner": sourceText("error.backend.routineFlowIntoOwner"),
  "not-on-path": sourceText("error.backend.routineFlowNotOnPath"),
  duplicate: sourceText("error.backend.routineFlowDuplicate"),
  cycle: sourceText("error.backend.routineFlowCycle"),
};

async function checkConnectProblems(): Promise<string[]> {
  const root = await mkdtemp(join(tmpdir(), "openbot-routine-flow-graph-parity-"));
  const database = new OpenBotDatabase(join(root, "profile"));
  try {
    await runCauseEffect(database.initialize());
    const store = routineFlowStore(database);
    const seed = (routineId: string, owner: string, links: readonly FlowLink[]): void => {
      database.connection
        .prepare(
          `INSERT INTO projection_agent_routines (routine_id, agent_id, name, instruction, active, timezone, created_at,
           updated_at, last_event_sequence) VALUES (?, ?, 'Parity routine', 'Check.', 1, 'UTC', ?, ?, 1)`,
        )
        .run(routineId, owner, NOW, NOW);
      for (const [index, entry] of links.entries()) {
        database.connection
          .prepare(
            `INSERT INTO routine_flow_links (link_id, routine_id, from_agent_id, to_agent_id, instruction, created_at)
             VALUES (?, ?, ?, ?, '', ?)`,
          )
          .run(`seed-${routineId}-${index}`, routineId, entry.fromAgentId, entry.toAgentId, NOW);
      }
    };
    return CONNECT_CASES.map(({ name, owner, links, from, to, expected }) => {
      seed(name, owner, links);
      const create = () =>
        store.createLink(owner, { routineId: name, fromAgentId: from, toAgentId: to, instruction: "  Do it.  " }, NOW);
      if (expected === null) {
        const { id: _id, ...created } = create();
        assert.deepEqual(
          created,
          { routineId: name, fromAgentId: from, toAgentId: to, instruction: "Do it.", createdAt: NOW },
          `${name} link differs`,
        );
      } else {
        assert.throws(create, { message: EXPECTED_TEXT[expected] }, `${name} error text`);
      }
      assert.equal(store.linksForRoutines([name]).length, links.length + (expected === null ? 1 : 0));
      return `connectProblem:${name}`;
    });
  } finally {
    database.close();
    await rm(root, { recursive: true, force: true });
  }
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const cases: string[] = [];
  for (const graph of GRAPHS) {
    const actual = [...routineFlowDepthsNative(graph.owner, graph.links).entries()];
    assert.deepEqual(actual, EXPECTED_DEPTHS[graph.name], `${graph.name} depths differ`);
    cases.push(`depths:${graph.name}`);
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
  cases.push(...(await checkConnectProblems()));

  const report = { ok: true, cases };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report)}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
