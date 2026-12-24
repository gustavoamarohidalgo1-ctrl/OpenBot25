import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowNode } from "@openbot/contracts/ipc";
import {
  githubEventFactsNative,
  githubFilterRefusesNative,
  workflowGitHubPayloadNative,
} from "../src/backend/workflows/github-matching-native";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "github-matching-native-e2e");
mkdirSync(outDir, { recursive: true });

function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map((entry) => canonical(entry)).join(",")}]`;
  if (typeof value === "object" && value !== null) {
    const entries = Object.entries(value).sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0));
    return `{${entries.map(([key, entry]) => `${JSON.stringify(key)}:${canonical(entry)}`).join(",")}}`;
  }
  return JSON.stringify(value) ?? "null";
}

const issueBody = {
  action: "opened",
  repository: { full_name: "acme/widgets" },
  sender: { login: "sam" },
  issue: {
    number: 7,
    title: "Bug report",
    body: "hi @openbot please look",
    user: { login: "sam", type: "User" },
    author_association: "MEMBER",
    labels: [{ name: "bug" }],
    state: "open",
    html_url: "https://github.com/acme/widgets/issues/7",
  },
};

const prBody = {
  ...issueBody,
  action: "closed",
  pull_request: {
    ...issueBody.issue,
    merged: true,
    base: { ref: "main" },
  },
};

const EXPECTED: Readonly<Record<string, string>> = {
  "facts-issue-opened": "sha256:099280b02b788276106a9476495f3aeaf3ec289719b174e072bcb7f61e809394",
  "facts-pr-merged":
    '"{\\"actor\\":\\"sam\\",\\"actorIsBot\\":false,\\"association\\":\\"MEMBER\\",\\"authorIsBot\\":false,\\"baseBranch\\":\\"main\\",\\"causedByBot\\":false,\\"data\\":{\\"action\\":\\"closed\\",\\"author\\":\\"sam\\",\\"body\\":\\"hi @openbot please look\\",\\"labels\\":[\\"bug\\"],\\"number\\":7,\\"pullRequest\\":true,\\"state\\":\\"open\\",\\"title\\":\\"Bug report\\",\\"url\\":\\"https://github.com/acme/widgets/issues/7\\"},\\"events\\":[\\"pr.merged\\"],\\"item\\":{\\"number\\":7,\\"pullRequest\\":true,\\"repository\\":\\"acme/widgets\\",\\"title\\":\\"Bug report\\"},\\"label\\":null,\\"labels\\":[\\"bug\\"],\\"objectKey\\":\\"close\\",\\"repository\\":\\"acme/widgets\\"}"',
  "facts-unknown-action": '"null"',
  "facts-bad-repo": '"null"',
  "filter-notbot": '"true"',
  payload: "sha256:30063ef957ae5668ca586d361cf47bc9d11fc9dc831b55a1007343c7e717c035",
};

function outcome(run: () => unknown): string {
  const text = JSON.stringify(run()) ?? "undefined";
  return text.length > 600 ? `sha256:${createHash("sha256").update(text).digest("hex")}` : text;
}

const node: WorkflowNode = {
  id: "n1",
  kind: "trigger",
  at: { x: 0, y: 0 },
  fields: { trigger: "github", event: "issue.opened", filters: "notBot" },
};
const facts = githubEventFactsNative("issues", issueBody, "openbot");
if (!facts) throw new Error("The issue event has no facts.");
const cases = [
  { name: "facts-issue-opened", run: () => githubEventFactsNative("issues", issueBody, "openbot") },
  { name: "facts-pr-merged", run: () => githubEventFactsNative("pull_request", prBody, "openbot") },
  {
    name: "facts-unknown-action",
    run: () => githubEventFactsNative("issues", { ...issueBody, action: "pinned" }, "openbot"),
  },
  {
    name: "facts-bad-repo",
    run: () => githubEventFactsNative("issues", { ...issueBody, repository: { full_name: "bad" } }, null),
  },
  { name: "filter-notbot", run: () => githubFilterRefusesNative(node, { ...facts, actorIsBot: true }) },
  {
    name: "payload",
    run: () => workflowGitHubPayloadNative("n1", "d1", "issue.opened", facts, "2026-12-10T00:00:00.000Z"),
  },
].map(({ name, run }) => ({
  name,
  check: () => assert.equal(outcome(() => canonical(run())), EXPECTED[name]),
}));

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
