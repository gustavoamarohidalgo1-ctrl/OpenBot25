import { STORAGE_LIMITS } from "@openbot/contracts/ipc";
import { nativeInlineAdapter } from "../native-request";
import type { WorkflowFileOwner, WorkflowFileOwnerSources } from "./workflow-file-owners-types";

export type { WorkflowFileOwner } from "./workflow-file-owners-types";

const { fileOwners } = nativeInlineAdapter(
  "workflows/workflow-file-owners",
  "openbot_native_workflow_file_owners_v1",
).required;

export function workflowFileOwners(sources: WorkflowFileOwnerSources): ReadonlyMap<string, WorkflowFileOwner> {
  const outputs = sources.outputs();
  if (outputs.length === 0) return new Map();
  const workflows = sources.workflows().map(({ id, title }) => ({ id, title }));
  const { folders, placement } = sources.folders(new Set(workflows.map(({ id }) => id)));
  const owners = fileOwners(
    outputs.map(({ attachmentId, workflowId, endedAt }) => ({ attachmentId, workflowId, endedAt })),
    workflows,
    folders.map(({ id, name }) => ({ id, name })),
    placement,
    STORAGE_LIMITS.title,
  );
  return new Map(owners.map((owner) => [owner.attachmentId, owner]));
}
