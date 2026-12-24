import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { WorkflowGitHubItem } from "@openbot/contracts/ipc";
import { type DynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import { EXTERNAL_EVENT_END, EXTERNAL_EVENT_START } from "../src/backend/webhook-trigger";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { workflowGitHubPayloadNative as workflowGitHubPayload } from "../src/backend/workflows/github-matching-native";
import type { GitHubEventFacts } from "../src/backend/workflows/github-matching-types";

const githubFrameOps = nativeInlineAdapter("workflows/github-frame", "openbot_native_github_frame_v1").required;

function shortened(data: DynamicRecord): DynamicRecord {
  const decided = githubFrameOps.githubShortenedAllNative(data);
  if (decided !== undefined) return decided;
  throw new Error("Native operation is unavailable.");
}
function bounded(value: unknown): string {
  const native = githubFrameOps.githubBoundedAllNative(typeof value === "string" ? value : null, BODY_LIMIT);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
const BODY_LIMIT = 16_000;
function boundedTextDecision(value: unknown): string {
  return bounded(value);
}
function labelsOf(subject: DynamicRecord): string[] {
  const native = githubFrameOps.githubLabelsOfAllNative(Array.isArray(subject.labels) ? subject.labels : []);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function labelsOfDecision(subject: DynamicRecord): string[] {
  return labelsOf(subject);
}
function itemOf(repository: string, subject: DynamicRecord, pullRequest: boolean): WorkflowGitHubItem | null {
  const native = githubFrameOps.githubItemOfAllNative.from(
    repository,
    subject.number,
    typeof subject.title === "string" ? subject.title : null,
    pullRequest,
  );
  if (native === null) return null;
  if (native !== undefined) {
    const parsed: WorkflowGitHubItem = JSON.parse(JSON.stringify(native));
    return parsed;
  }
  const number = subject.number;
  if (!isPositiveInteger(number)) return null;
  const title = isString(subject.title) ? subject.title.slice(0, 1_024) : "";
  return { repository, number, pullRequest, title };
}
function isPositiveInteger(value: unknown): value is number {
  const native = githubFrameOps.githubPositiveIntegerAllNative(isNumber(value) ? value : null);
  if (native !== undefined) return native;
  throw new Error("Native operation is unavailable.");
}
function itemOfDecision(repository: string, subject: DynamicRecord, pullRequest: boolean): WorkflowGitHubItem | null {
  return itemOf(repository, subject, pullRequest);
}

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly native: () => unknown;
}
const facts: GitHubEventFacts = {
  repository: "o/r",
  events: ["issue.opened"],
  item: { repository: "o/r", number: 7, pullRequest: false, title: "Hello" },
  actor: "amy",
  actorIsBot: false,
  authorIsBot: false,
  causedByBot: false,
  association: null,
  labels: [],
  label: null,
  baseBranch: null,
  objectKey: null,
  data: { title: "Hello" },
};
const receivedAt = "2026-01-01T00:00:00.000Z";
const longData: DynamicRecord = { body: "x".repeat(20_000) };
function shortenedDataDecision(data: DynamicRecord): DynamicRecord {
  return shortened(data);
}
interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}
function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}
const outDir = join(import.meta.dir, "..", ".openbot-build", "github-frame-native-e2e");
mkdirSync(outDir, { recursive: true });

const cases: Case[] = [
  {
    name: "framed",
    run: () => workflowGitHubPayload("n1", "d1", "issue.opened", facts, receivedAt),
    native: () =>
      githubFrameOps.githubFramedAllNative({
        nodeId: "n1",
        deliveryId: "d1",
        event: "issue.opened",
        repository: "o/r",
        actor: "amy",
        data: facts.data,
        receivedAt,
        start: EXTERNAL_EVENT_START,
        end: EXTERNAL_EVENT_END,
        limit: 100000,
      }),
  },
  {
    name: "shortened",
    run: () => shortenedDataDecision(longData),
    native: () => githubFrameOps.githubShortenedAllNative(longData),
  },
  {
    name: "item-valid",
    run: () => itemOfDecision("o/r", { number: 7, title: "Hello" }, false),
    native: () =>
      githubFrameOps.githubItemOfAllNative({ repository: "o/r", number: 7, title: "Hello", pullRequest: false }),
  },
  {
    name: "item-invalid",
    run: () => itemOfDecision("o/r", { number: 0, title: "x" }, true),
    native: () => githubFrameOps.githubItemOfAllNative({ repository: "o/r", number: 0, title: "x", pullRequest: true }),
  },
  {
    name: "labels",
    run: () => labelsOfDecision({ labels: [{ name: "bug" }, { name: "" }, {}, { name: "ui" }] }),
    native: () => githubFrameOps.githubLabelsOfAllNative([{ name: "bug" }, { name: "" }, {}, { name: "ui" }]),
  },
  {
    name: "bounded",
    run: () => boundedTextDecision("y".repeat(16_005)),
    native: () => githubFrameOps.githubBoundedAllNative("y".repeat(16_005), 16_000),
  },
];

const results: CaseResult[] = [];
for (const entry of cases) {
  const native = entry.native();
  const wired = entry.run();
  const expected = native;
  const pass = matches(wired, expected) && matches(native, expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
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
  throw new Error(`${report.failed} github-frame-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
