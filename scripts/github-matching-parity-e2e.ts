import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { WorkflowGitHubEvent, WorkflowGraph, WorkflowNode } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";

import type { GitHubEventFacts } from "../src/backend/workflows/github-matching-types";
import {
  githubEventFactsNative,
  githubFilterRefusesNative,
  githubTriggerMatchesNative,
  githubTriggerRepositoriesNative,
  withoutStaleGitHubRepositoriesNative,
  workflowGitHubPayloadNative,
} from "../src/backend/workflows/github-matching-native";

const OUT = resolve(import.meta.dirname, "../.openbot-build/github-matching-parity-e2e");
const BOT = "openbot";

function libraryFile():
  | "openbot_github_matching.dll"
  | "libopenbot_github_matching.dylib"
  | "libopenbot_github_matching.so" {
  if (process.platform === "win32") return "openbot_github_matching.dll";
  if (process.platform === "darwin") return "libopenbot_github_matching.dylib";
  return "libopenbot_github_matching.so";
}

interface FactsCase {
  readonly name: string;
  readonly event: string;
  readonly body: unknown;
  readonly bot: string | null;
}

function subject(overrides: DynamicRecord = {}): DynamicRecord {
  return {
    number: 7,
    title: "Bug report",
    body: "hello @openbot please look",
    html_url: "https://github.com/owner/repo/issues/7",
    user: { login: "alice", type: "User" },
    state: "open",
    author_association: "OWNER",
    labels: [{ name: "Bug" }, { name: "Help Wanted" }, {}, { name: "" }],
    ...overrides,
  };
}

function pullSubject(overrides: DynamicRecord = {}): DynamicRecord {
  return subject({
    number: 12,
    title: "Add feature",
    body: "@openbot review this",
    html_url: "https://github.com/owner/repo/pull/12",
    base: { ref: "main" },
    ...overrides,
  });
}

function webhook(event: string, action: string, extra: DynamicRecord): DynamicRecord {
  return {
    repository: { full_name: "owner/repo" },
    sender: { login: "alice", type: "User" },
    action,
    [event]: extra,
  };
}

function cases(): FactsCase[] {
  const list: FactsCase[] = [
    { name: "issue-opened-mention", event: "issues", bot: BOT, body: webhook("issue", "opened", subject()) },
    {
      name: "issue-opened-no-mention",
      event: "issues",
      bot: BOT,
      body: webhook("issue", "opened", subject({ body: "just a bug" })),
    },
    {
      name: "issue-opened-email-not-mention",
      event: "issues",
      bot: BOT,
      body: webhook("issue", "opened", subject({ body: "mail me a@openbot today" })),
    },
    {
      name: "issue-opened-slash-not-mention",
      event: "issues",
      bot: BOT,
      body: webhook("issue", "opened", subject({ body: "see x/@openbot" })),
    },
    {
      name: "pr-opened-mention",
      event: "pull_request",
      bot: BOT,
      body: webhook("pull_request", "opened", pullSubject()),
    },
    {
      name: "pr-closed-merged",
      event: "pull_request",
      bot: BOT,
      body: webhook("pull_request", "closed", pullSubject({ merged: true, state: "closed" })),
    },
    {
      name: "pr-closed-unmerged",
      event: "pull_request",
      bot: BOT,
      body: webhook("pull_request", "closed", pullSubject({ merged: false, state: "closed" })),
    },
    { name: "issue-closed", event: "issues", bot: BOT, body: webhook("issue", "closed", subject({ state: "closed" })) },
    {
      name: "issue-reopened",
      event: "issues",
      bot: BOT,
      body: webhook("issue", "reopened", subject({ state: "open" })),
    },
    {
      name: "issue-labeled",
      event: "issues",
      bot: BOT,
      body: { ...webhook("issue", "labeled", subject()), label: { name: "Priority" } },
    },
    {
      name: "pr-labeled",
      event: "pull_request",
      bot: BOT,
      body: { ...webhook("pull_request", "labeled", pullSubject()), label: { name: "Priority" } },
    },
    {
      name: "issue-assigned",
      event: "issues",
      bot: BOT,
      body: { ...webhook("issue", "assigned", subject()), assignee: { login: "Bob" } },
    },
    {
      name: "pr-synchronize",
      event: "pull_request",
      bot: BOT,
      body: webhook("pull_request", "synchronize", pullSubject()),
    },
    {
      name: "pr-review-requested",
      event: "pull_request",
      bot: BOT,
      body: { ...webhook("pull_request", "review_requested", pullSubject()), requested_reviewer: { login: "Carol" } },
    },
    {
      name: "issue-comment-mention",
      event: "issue_comment",
      bot: BOT,
      body: {
        repository: { full_name: "owner/repo" },
        sender: { login: "alice", type: "User" },
        action: "created",
        issue: subject({ pull_request: { url: "https://api.github.com/x" } }),
        comment: {
          id: 99,
          body: "@openbot hi there",
          user: { login: "bob", type: "User" },
          html_url: "https://github.com/owner/repo/pull/7#issuecomment-99",
          author_association: "FIRST_TIMER",
        },
      },
    },
    {
      name: "issue-comment-not-created",
      event: "issue_comment",
      bot: BOT,
      body: {
        repository: { full_name: "owner/repo" },
        sender: { login: "alice", type: "User" },
        action: "edited",
        issue: subject(),
        comment: { id: 99, body: "hi", user: { login: "bob" } },
      },
    },
    {
      name: "pr-review-submitted",
      event: "pull_request_review",
      bot: BOT,
      body: {
        repository: { full_name: "owner/repo" },
        sender: { login: "carol", type: "User" },
        action: "submitted",
        pull_request: pullSubject(),
        review: {
          id: 5,
          body: "looks good @openbot",
          state: "APPROVED",
          user: { login: "carol", type: "User" },
          html_url: "https://github.com/owner/repo/pull/12#pullrequestreview-5",
        },
      },
    },
    {
      name: "check-suite-failed",
      event: "check_suite",
      bot: BOT,
      body: {
        repository: { full_name: "owner/repo" },
        sender: { login: "alice", type: "User" },
        action: "completed",
        check_suite: {
          conclusion: "failure",
          pull_requests: [{ number: 12, base: { ref: "main" } }],
          app: { name: "CI" },
          head_branch: "feat-x",
        },
      },
    },
    {
      name: "check-suite-success",
      event: "check_suite",
      bot: BOT,
      body: {
        repository: { full_name: "owner/repo" },
        sender: { login: "alice", type: "User" },
        action: "completed",
        check_suite: { conclusion: "success", pull_requests: [{ number: 12 }] },
      },
    },
    {
      name: "check-suite-no-pull",
      event: "check_suite",
      bot: BOT,
      body: {
        repository: { full_name: "owner/repo" },
        sender: { login: "alice", type: "User" },
        action: "completed",
        check_suite: { conclusion: "timed_out", pull_requests: [] },
      },
    },
    {
      name: "invalid-repository",
      event: "issues",
      bot: BOT,
      body: { ...webhook("issue", "opened", subject()), repository: { full_name: "bad name" } },
    },
    {
      name: "missing-sender-login",
      event: "issues",
      bot: BOT,
      body: { ...webhook("issue", "opened", subject()), sender: { type: "User" } },
    },
    {
      name: "bot-actor",
      event: "issues",
      bot: BOT,
      body: {
        ...webhook("issue", "opened", subject({ user: { login: "openbot[bot]", type: "Bot" } })),
        sender: { login: "openbot[bot]", type: "Bot" },
      },
    },
    {
      name: "long-body-truncated",
      event: "issues",
      bot: BOT,
      body: webhook("issue", "opened", subject({ body: "x".repeat(17_000) })),
    },
    {
      name: "long-title-truncated",
      event: "issues",
      bot: BOT,
      body: webhook("issue", "opened", subject({ title: "t".repeat(1_100) })),
    },
    {
      name: "huge-body-gate-fallback",
      event: "issues",
      bot: BOT,
      body: webhook("issue", "opened", subject({ body: "y".repeat(300_000) })),
    },
    { name: "bot-null", event: "issues", bot: null, body: webhook("issue", "opened", subject()) },
    {
      name: "missing-action",
      event: "issues",
      bot: BOT,
      body: { repository: { full_name: "owner/repo" }, sender: { login: "alice" }, issue: subject() },
    },
    { name: "body-string", event: "issues", bot: BOT, body: "not a record" },
    { name: "body-array", event: "issues", bot: BOT, body: [1, 2, 3] },
    { name: "body-null", event: "issues", bot: BOT, body: null },
  ];
  return list;
}

function makeNode(fields: Record<string, string>): WorkflowNode {
  return { id: "trigger", kind: "trigger", at: { x: 0, y: 0 }, fields };
}

function makeFacts(overrides: Partial<GitHubEventFacts> = {}): GitHubEventFacts {
  return {
    repository: "owner/repo",
    events: ["issue.opened"],
    item: { repository: "owner/repo", number: 7, pullRequest: false, title: "Bug report" },
    actor: "alice",
    actorIsBot: false,
    authorIsBot: false,
    causedByBot: false,
    association: "OWNER",
    labels: ["Bug"],
    label: null,
    baseBranch: null,
    objectKey: null,
    data: { action: "opened" },
    ...overrides,
  };
}

function makeGraph(nodes: WorkflowNode[]): WorkflowGraph {
  return { nodes, edges: [], strokes: [] };
}

interface GraphCase {
  readonly name: string;
  readonly graph: WorkflowGraph;
  readonly unchanged: boolean;
}

const GRAPH_CASES: readonly GraphCase[] = [
  {
    name: "stale-none-no-trigger",
    unchanged: true,
    graph: makeGraph([
      { id: "step", kind: "prompt", at: { x: 0, y: 0 }, fields: { text: "hi", repositories: "other/repo" } },
    ]),
  },
  {
    name: "stale-none-matching",
    unchanged: true,
    graph: makeGraph([
      makeNode({ trigger: "github", repository: "owner/repo", repositories: "owner/repo\nother/repo" }),
    ]),
  },
  {
    name: "stale-none-no-repositories-field",
    unchanged: true,
    graph: makeGraph([makeNode({ trigger: "github", repository: "owner/repo" })]),
  },
  {
    name: "stale-first-differs",
    unchanged: false,
    graph: makeGraph([
      makeNode({ trigger: "github", repository: "owner/repo", repositories: "other/repo\nowner/repo" }),
    ]),
  },
  {
    name: "stale-empty-repositories",
    unchanged: false,
    graph: makeGraph([makeNode({ trigger: "github", repository: "owner/repo", repositories: "" })]),
  },
  {
    name: "stale-repository-missing",
    unchanged: false,
    graph: makeGraph([makeNode({ trigger: "github", repositories: "owner/repo" })]),
  },
  {
    name: "stale-two-nodes-one",
    unchanged: false,
    graph: makeGraph([
      makeNode({ trigger: "github", repository: "owner/repo", repositories: "other/repo" }),
      { id: "step", kind: "prompt", at: { x: 300, y: 0 }, fields: { text: "hi" } },
    ]),
  },
  {
    name: "stale-none-schedule-trigger",
    unchanged: true,
    graph: makeGraph([makeNode({ trigger: "schedule", repository: "owner/repo", repositories: "other/repo" })]),
  },
];

interface NodeCase {
  readonly name: string;
  readonly node: WorkflowNode;
}

const REPOSITORY_CASES: readonly NodeCase[] = [
  {
    name: "repos-dedupe",
    node: makeNode({
      trigger: "github",
      repository: "owner/repo",
      repositories: "owner/repo\nFoo/Bar\nfoo/bar\nbad name\nOWNER/REPO",
    }),
  },
  {
    name: "repos-first-differs",
    node: makeNode({ trigger: "github", repository: "owner/repo", repositories: "other/repo\nowner/repo" }),
  },
  { name: "repos-missing-list", node: makeNode({ trigger: "github", repository: "owner/repo" }) },
  { name: "repos-invalid-first", node: makeNode({ trigger: "github", repository: "bad name" }) },
  { name: "repos-not-github", node: makeNode({ trigger: "schedule", repository: "owner/repo" }) },
  {
    name: "repos-not-trigger-kind",
    node: { id: "n", kind: "prompt", at: { x: 0, y: 0 }, fields: { trigger: "github", repository: "owner/repo" } },
  },
];

interface FilterCase {
  readonly name: string;
  readonly node: WorkflowNode;
  readonly facts: GitHubEventFacts;
}

const FILTER_CASES: readonly FilterCase[] = [
  { name: "notbot-bot-actor", node: makeNode({ filters: "notBot" }), facts: makeFacts({ actorIsBot: true }) },
  { name: "notbot-author-bot", node: makeNode({ filters: "notBot" }), facts: makeFacts({ authorIsBot: true }) },
  { name: "notbot-clean", node: makeNode({ filters: "notBot" }), facts: makeFacts() },
  { name: "firsttime-owner", node: makeNode({ filters: "firstTime" }), facts: makeFacts({ association: "OWNER" }) },
  {
    name: "firsttime-first-timer",
    node: makeNode({ filters: "firstTime" }),
    facts: makeFacts({ association: "FIRST_TIMER" }),
  },
  { name: "title-match", node: makeNode({ filters: "title", titleText: "bug" }), facts: makeFacts() },
  { name: "title-miss", node: makeNode({ filters: "title", titleText: "feature" }), facts: makeFacts() },
  {
    name: "branch-match",
    node: makeNode({ filters: "branch", event: "pr.opened", branch: "main" }),
    facts: makeFacts({ baseBranch: "main" }),
  },
  {
    name: "branch-miss",
    node: makeNode({ filters: "branch", event: "pr.opened", branch: "dev" }),
    facts: makeFacts({ baseBranch: "main" }),
  },
  {
    name: "branch-ignored-for-issue",
    node: makeNode({ filters: "branch", event: "issue.opened", branch: "dev" }),
    facts: makeFacts(),
  },
  { name: "labels-hit", node: makeNode({ labels: "bug\nhelp" }), facts: makeFacts() },
  { name: "labels-miss", node: makeNode({ labels: "other" }), facts: makeFacts() },
  {
    name: "labeled-hit",
    node: makeNode({ event: "issue.labeled", labels: "bug" }),
    facts: makeFacts({ events: ["issue.labeled"], label: "BUG" }),
  },
  {
    name: "labeled-miss-null",
    node: makeNode({ event: "issue.labeled", labels: "bug" }),
    facts: makeFacts({ events: ["issue.labeled"], label: null }),
  },
];

interface MatchCase {
  readonly name: string;
  readonly node: WorkflowNode;
  readonly facts: GitHubEventFacts;
}

const MATCH_CASES: readonly MatchCase[] = [
  {
    name: "match-basic",
    node: makeNode({ trigger: "github", repository: "owner/repo", event: "issue.opened" }),
    facts: makeFacts(),
  },
  {
    name: "match-repo-case-insensitive",
    node: makeNode({ trigger: "github", repository: "OWNER/REPO", event: "issue.opened" }),
    facts: makeFacts(),
  },
  {
    name: "match-wrong-repo",
    node: makeNode({ trigger: "github", repository: "other/repo", event: "issue.opened" }),
    facts: makeFacts(),
  },
  {
    name: "match-event-absent",
    node: makeNode({ trigger: "github", repository: "owner/repo", event: "issue.opened" }),
    facts: makeFacts({ events: ["comment"] }),
  },
  {
    name: "match-bad-event",
    node: makeNode({ trigger: "github", repository: "owner/repo", event: "bogus" }),
    facts: makeFacts({ events: ["comment"] }),
  },
];

interface PayloadCase {
  readonly name: string;
  readonly facts: GitHubEventFacts;
  readonly event: WorkflowGitHubEvent;
}

function payloadCases(): PayloadCase[] {
  const opened = githubEventFactsNative("issues", cases()[0]?.body, BOT);
  assert.ok(opened, "payload fixture facts");
  return [
    { name: "payload-small", facts: opened, event: "issue.opened" },
    {
      name: "payload-large-shortened",
      facts: makeFacts({
        data: {
          action: "opened",
          body: "x".repeat(70_000),
          labels: ["a".repeat(1_500), 42, true, null],
          nested: { note: "y".repeat(1_500) },
        },
      }),
      event: "issue.opened",
    },
    {
      name: "payload-astral-gate",
      facts: makeFacts({
        data: { action: "opened", body: `${"x".repeat(1_500)}${"😀".repeat(10)}` },
      }),
      event: "issue.opened",
    },
  ];
}

const FACT_DIGESTS: Readonly<Record<string, string>> = {
  "issue-opened-mention": "f94db7c20256f1fd",
  "issue-opened-no-mention": "f1a7d8e7307112f5",
  "issue-opened-email-not-mention": "7f74a3d4cc167fe2",
  "issue-opened-slash-not-mention": "0e03250a49adfb7a",
  "pr-opened-mention": "764103bf6a7a8a2b",
  "pr-closed-merged": "a935f328bccacc53",
  "pr-closed-unmerged": "74234e98afe7498f",
  "issue-closed": "172eb6ef65218545",
  "issue-reopened": "74234e98afe7498f",
  "issue-labeled": "fea004f734445b3d",
  "pr-labeled": "74234e98afe7498f",
  "issue-assigned": "25e78dc0a950a7e7",
  "pr-synchronize": "1114aab2cb66d21c",
  "pr-review-requested": "22960f184ae4fe78",
  "issue-comment-mention": "19c0000fd13db6bc",
  "issue-comment-not-created": "74234e98afe7498f",
  "pr-review-submitted": "4cd6d0c595115743",
  "check-suite-failed": "a07cf3f4f2ad07ca",
  "check-suite-success": "74234e98afe7498f",
  "check-suite-no-pull": "74234e98afe7498f",
  "invalid-repository": "74234e98afe7498f",
  "missing-sender-login": "74234e98afe7498f",
  "bot-actor": "8ae3cfa1bb38d215",
  "long-body-truncated": "acf20848a06391be",
  "long-title-truncated": "b736b50ed59d7173",
  "huge-body-gate-fallback": "c083335213facd69",
  "bot-null": "16776e7deddbf38e",
  "missing-action": "74234e98afe7498f",
  "body-string": "74234e98afe7498f",
  "body-array": "74234e98afe7498f",
  "body-null": "74234e98afe7498f",
};

const PAYLOAD_DIGESTS: Readonly<Record<string, string>> = {
  "payload-small": "cd29dd2a9de58798",
  "payload-large-shortened": "24f3b5db8fe1b812",
  "payload-astral-gate": "3ee16c1b1d9d36aa",
};

const EXPECTED_REPOSITORIES: Readonly<Record<string, readonly string[]>> = {
  "repos-dedupe": ["owner/repo", "Foo/Bar"],
  "repos-first-differs": ["owner/repo"],
  "repos-missing-list": ["owner/repo"],
  "repos-invalid-first": [],
  "repos-not-github": [],
  "repos-not-trigger-kind": [],
};

const REFUSED_FILTERS = new Set(["notbot-bot-actor", "notbot-author-bot", "firsttime-owner", "title-miss", "branch-miss", "labels-miss", "labeled-miss-null"]);

const MATCHED_TRIGGERS = new Set(["match-basic", "match-repo-case-insensitive"]);

const EXPECTED_GRAPHS: Readonly<Record<string, object>> = {
  "stale-none-no-trigger": {"nodes": [{"id": "step", "kind": "prompt", "at": {"x": 0, "y": 0}, "fields": {"text": "hi", "repositories": "other/repo"}}], "edges": [], "strokes": []},
  "stale-none-matching": {"nodes": [{"id": "trigger", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "github", "repository": "owner/repo", "repositories": "owner/repo\nother/repo"}}], "edges": [], "strokes": []},
  "stale-none-no-repositories-field": {"nodes": [{"id": "trigger", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "github", "repository": "owner/repo"}}], "edges": [], "strokes": []},
  "stale-first-differs": {"nodes": [{"id": "trigger", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "github", "repository": "owner/repo"}}], "edges": [], "strokes": []},
  "stale-empty-repositories": {"nodes": [{"id": "trigger", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "github", "repository": "owner/repo"}}], "edges": [], "strokes": []},
  "stale-repository-missing": {"nodes": [{"id": "trigger", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "github"}}], "edges": [], "strokes": []},
  "stale-two-nodes-one": {"nodes": [{"id": "trigger", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "github", "repository": "owner/repo"}}, {"id": "step", "kind": "prompt", "at": {"x": 300, "y": 0}, "fields": {"text": "hi"}}], "edges": [], "strokes": []},
  "stale-none-schedule-trigger": {"nodes": [{"id": "trigger", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "schedule", "repository": "owner/repo", "repositories": "other/repo"}}], "edges": [], "strokes": []},
};

const digest = (text: string) => createHash("sha256").update(text).digest("hex").slice(0, 16);

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_GITHUB_MATCHING_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `GitHub matching library not found at ${libraryPath}`);

  const names: string[] = [];
  for (const entry of cases()) {
    const actual = githubEventFactsNative(entry.event, entry.body, entry.bot);
    assert.equal(digest(JSON.stringify(actual)), FACT_DIGESTS[entry.name], `${entry.name} facts differ`);
    names.push(entry.name);
  }
  for (const entry of REPOSITORY_CASES) {
    assert.deepEqual(
      githubTriggerRepositoriesNative(entry.node),
      EXPECTED_REPOSITORIES[entry.name],
      `${entry.name} repositories differ`,
    );
    names.push(entry.name);
  }
  for (const entry of FILTER_CASES) {
    assert.equal(
      githubFilterRefusesNative(entry.node, entry.facts),
      REFUSED_FILTERS.has(entry.name),
      `${entry.name} filter differs`,
    );
    names.push(entry.name);
  }
  for (const entry of MATCH_CASES) {
    assert.equal(
      githubTriggerMatchesNative(entry.node, entry.facts),
      MATCHED_TRIGGERS.has(entry.name),
      `${entry.name} match differs`,
    );
    names.push(entry.name);
  }
  for (const entry of payloadCases()) {
    const actual = workflowGitHubPayloadNative(
      "node-1",
      "delivery-1",
      entry.event,
      entry.facts,
      "2026-01-01T00:00:00.000Z",
    );
    assert.equal(digest(actual), PAYLOAD_DIGESTS[entry.name], `${entry.name} payload differs`);
    names.push(entry.name);
  }
  for (const entry of GRAPH_CASES) {
    const actual = withoutStaleGitHubRepositoriesNative(entry.graph);
    assert.deepEqual(actual, EXPECTED_GRAPHS[entry.name], `${entry.name} graph differs`);
    if (entry.unchanged) assert.equal(actual, entry.graph, `${entry.name} should keep graph identity`);
    else assert.notEqual(actual, entry.graph, `${entry.name} should copy graph`);
    names.push(entry.name);
  }

  const report = { ok: true, libraryPath, cases: names, scenariosEqual: true };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ ok: true, scenariosEqual: true, cases: names })}\n`);
  process.exit(0);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
