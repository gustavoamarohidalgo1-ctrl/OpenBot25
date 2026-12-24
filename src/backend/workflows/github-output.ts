import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import * as contract from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { nativeInlineAdapter, requireNative, requireTruthyNative } from "../native-request";
import { extractJsonObject, StructuredOutputError } from "../structured-output";
import { EXTERNAL_EVENT_END, EXTERNAL_EVENT_START } from "../webhook-trigger";
import { githubTriggerRepositoriesNative } from "./github-matching-native";
import type { GitHubOutputChoice, GitHubOutputFill, GitHubOutputPlan } from "./github-output-types";
import {
  GITHUB_BODY_LIMIT,
  type WorkflowGitHubChange,
  type WorkflowGitHubChangeResult,
  type WorkflowGitHubFiles,
} from "./workflow-github-api";
import { fieldText } from "./workflow-walk";

export type { GitHubOutputChoice, GitHubOutputFill, GitHubOutputPlan } from "./github-output-types";

const { required, decode, select, nullableShape } = nativeInlineAdapter(
  "workflows/github-output",
  "openbot_native_github_output_v1",
);
const TITLE_LIMIT = 256;
const PLAN_ERRORS = {
  actionMissing: "error.workflow.githubActionMissing",
  repositoryMissing: "error.workflow.githubRepositoryMissing",
  itemMissing: "error.workflow.githubItemMissing",
  pullRequestOnly: "error.workflow.githubPullRequestOnly",
  eventText: "error.workflow.githubEventText",
  textMissing: "error.workflow.githubTextMissing",
  choiceMissing: "error.workflow.githubChoiceMissing",
} as const;

export function githubOutputPlan(
  node: contract.WorkflowNode,
  input: string,
  graph: contract.WorkflowGraph | null,
  triggerNodeId: string | null,
  runItem: contract.WorkflowGitHubItem | null,
  files: WorkflowGitHubFiles | null = null,
  fill: GitHubOutputFill = (text) => text,
): GitHubOutputPlan {
  const trigger = graph?.nodes.find(({ id }) => id === triggerNodeId);
  const repositoryText = fieldText(node, "repository");
  const planWith = (filled: object) =>
    requireNative(
      decode("githubOutputPlanNative", {
        op: "outputPlan",
        actionValue: node.fields.action ?? null,
        actions: contract.WORKFLOW_GITHUB_ACTIONS,
        repositoryText,
        repositoryValid: contract.isGitHubRepositoryName(repositoryText),
        triggerRepositories: trigger ? githubTriggerRepositoriesNative(trigger) : [],
        runItem,
        itemText: fieldText(node, "item"),
        input,
        labelsFromText: fieldText(node, "labelsFrom"),
        personFieldText: fieldText(node, "person"),
        reasonValue: node.fields.reason ?? null,
        closeReasons: contract.WORKFLOW_GITHUB_CLOSE_REASONS,
        prActions: contract.WORKFLOW_GITHUB_PULL_REQUEST_ACTIONS,
        bodyLimit: GITHUB_BODY_LIMIT,
        titleLimit: TITLE_LIMIT,
        files,
        start: EXTERNAL_EVENT_START,
        end: EXTERNAL_EVENT_END,
        ...filled,
      }),
    );
  let plan = planWith({ fillsProvided: false, labelsList: [], personFill: null, titleFill: null });
  if (plan.kind === "needsFill") {
    const { fills } = plan;
    const filled = (name: string, reader: Parameters<GitHubOutputFill>[1]) =>
      fills.includes(name) ? fill(fieldText(node, name), reader) : "";
    plan = planWith({
      fillsProvided: true,
      labelsList: contract.workflowListField(filled("labels", "lines")),
      personFill: filled("person", "person"),
      titleFill: filled("title", "person"),
    });
  }
  if (plan.kind === "error") return { kind: "failed", error: sourceText(PLAN_ERRORS[plan.error]) };
  return requireTruthyNative(plan.kind !== "needsFill" && plan);
}

export const githubOutputInput = (inputs: readonly string[], message: string | null = null) =>
  required.githubOutputInputNative(inputs, message, EXTERNAL_EVENT_START, INPUT_LIMITS.workflowStepInput);

export const withoutEvents = (input: string) =>
  required.withoutEventsNative(input, EXTERNAL_EVENT_START, EXTERNAL_EVENT_END);

const choiceFields = (
  { labels, people }: contract.WorkflowGitHubRepositoryOptions,
  { labels: chooseLabels, person: choosePerson }: GitHubOutputChoice,
) => ({ labelNames: labels.map(({ name }) => name), people, chooseLabels, choosePerson });

export const githubChoicePrompt = (
  input: string,
  options: contract.WorkflowGitHubRepositoryOptions,
  choice: GitHubOutputChoice,
) => required.githubChoicePromptNative({ input, ...choiceFields(options, choice) });

export function githubChoices(
  answer: string,
  options: contract.WorkflowGitHubRepositoryOptions,
  choice: GitHubOutputChoice,
) {
  try {
    const request = { op: "choices", parsed: extractJsonObject(answer), ...choiceFields(options, choice) };
    return requireNative(nullableShape(request, { labels: "strings", people: "strings" }, "result"));
  } catch (error) {
    if (error instanceof StructuredOutputError) return null;
    throw error;
  }
}

export const githubChangeKeys = ({ action, labels, people }: WorkflowGitHubChange) =>
  required.githubChangeKeysNative(action, labels, people);

export const githubResultKeys = (
  { action, labels, people }: WorkflowGitHubChange,
  { created }: WorkflowGitHubChangeResult,
) => requireNative(select("strings", { op: "resultKeys", action, labels, people, created }, "keys"));

export const githubOutputText = (
  { repository, number }: WorkflowGitHubChange,
  result: WorkflowGitHubChangeResult | null,
) =>
  requireNative(
    select(
      "text",
      {
        op: "outputText",
        repository,
        changeNumber: number,
        resultUrl: result?.url ?? null,
        createdKind: result?.created?.kind ?? null,
        createdNumber: result?.created?.kind === "issue" ? result.created.number : null,
      },
      "text",
    ),
  );
