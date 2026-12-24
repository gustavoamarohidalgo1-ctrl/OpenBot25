import * as github from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, nativeInlineAdapter, requireNative } from "../native-request";
import type { GitHubActionRecord } from "./workflow-github-store";

const native = nativeInlineAdapter("workflows/workflow-github-store", "openbot_native_workflow_github_store_v1");
export const { workflowGitHubObjectIdNative, workflowGitHubItemNative, workflowGitHubWaitingNative } = native.required;

export const workflowGitHubDeliveryNative = (row: DynamicRecord) =>
  native.required.delivery(
    row,
    github.WORKFLOW_GITHUB_EVENTS,
    github.WORKFLOW_GITHUB_DELIVERY_OUTCOMES,
    github.WORKFLOW_GITHUB_SKIP_REASONS,
  );

export const workflowGitHubActionNative = (row: DynamicRecord, statuses: readonly string[]) =>
  requireNative(
    nativeDocument<GitHubActionRecord>("object", JSON.stringify(native({ op: "action", row, statuses }))),
  );
