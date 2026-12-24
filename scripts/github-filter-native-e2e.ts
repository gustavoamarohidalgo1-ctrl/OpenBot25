import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowGraph, WorkflowNode } from "@openbot/contracts/ipc";
import {
  githubEventFactsNative,
  githubFilterRefusesNative,
  githubTriggerMatchesNative,
  withoutStaleGitHubRepositoriesNative,
} from "../src/backend/workflows/github-matching-native";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "filter-notbot": false,
  "filter-firsttime": true,
  "filter-title": true,
  "trigger-match": true,
  "trigger-miss": false,
  "without-stale": {
    nodes: [
      {
        id: "n1",
        kind: "trigger",
        at: {
          x: 0,
          y: 0
        },
        fields: {
          trigger: "github",
          repository: "acme/widgets"
        }
      },
      {
        id: "n2",
        kind: "trigger",
        at: {
          x: 10,
          y: 0
        },
        fields: {
          trigger: "github",
          repository: "acme/widgets",
          repositories: "acme/widgets"
        }
      },
      {
        id: "n3",
        kind: "agent",
        at: {
          x: 20,
          y: 0
        },
        fields: {
          agentId: "a1"
        }
      }
    ],
    edges: [],
    strokes: []
  }
};

const nodeWith = (fields: WorkflowNode["fields"]): WorkflowNode => ({
  id: "node-1",
  kind: "trigger",
  at: { x: 0, y: 0 },
  fields,
});
const facts = githubEventFactsNative(
  "issues",
  {
    repository: { full_name: "acme/widgets" },
    sender: { login: "ada", type: "User" },
    action: "labeled",
    issue: {
      number: 3,
      title: "Crash on save",
      body: "it broke",
      html_url: "https://github.com/acme/widgets/issues/3",
      state: "open",
      author_association: "OWNER",
      labels: [{ name: "Bug" }],
      user: { login: "ada", type: "User" },
    },
    label: { name: "Bug" },
  },
  null,
);
if (!facts) throw new Error("The GitHub event has no facts.");
const refuses = (fields: WorkflowNode["fields"]) => githubFilterRefusesNative(nodeWith(fields), facts);
const matchesTrigger = (event: string) =>
  githubTriggerMatchesNative(
    nodeWith({ trigger: "github", event, repository: "acme/widgets", repositories: "acme/widgets" }),
    facts,
  );
const graph: WorkflowGraph = {
  nodes: [
    {
      id: "n1",
      kind: "trigger",
      at: { x: 0, y: 0 },
      fields: { trigger: "github", repository: "acme/widgets", repositories: "other/repo\nacme/widgets" },
    },
    {
      id: "n2",
      kind: "trigger",
      at: { x: 10, y: 0 },
      fields: { trigger: "github", repository: "acme/widgets", repositories: "acme/widgets" },
    },
    { id: "n3", kind: "agent", at: { x: 20, y: 0 }, fields: { agentId: "a1" } },
  ],
  edges: [],
  strokes: [],
};

const cases = [
  { name: "filter-notbot", run: () => refuses({ event: "issue.labeled", filters: "notBot", labels: "bug" }) },
  { name: "filter-firsttime", run: () => refuses({ event: "issue.labeled", filters: "firstTime" }) },
  { name: "filter-title", run: () => refuses({ event: "issue.labeled", filters: "title", titleText: "missing words" }) },
  { name: "trigger-match", run: () => matchesTrigger("issue.labeled") },
  { name: "trigger-miss", run: () => matchesTrigger("pr.opened") },
  { name: "without-stale", run: () => withoutStaleGitHubRepositoriesNative(graph) },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "github-filter-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} github-filter-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
