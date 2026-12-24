import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";
import { type WorkflowFileOwner, workflowFileOwners } from "../src/backend/workflows/workflow-file-owners";

const { fileOwners: workflowFileOwnersNative } = nativeInlineAdapter(
  "workflows/workflow-file-owners",
  "openbot_native_workflow_file_owners_v1",
).api;
type WorkflowFileOwnerEntry = WorkflowFileOwner & { attachmentId: string };

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-file-owners-native-e2e");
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

function sameOwners(
  actual: readonly WorkflowFileOwnerEntry[] | undefined,
  expected: readonly WorkflowFileOwnerEntry[],
): boolean {
  if (actual === undefined || actual.length !== expected.length) return false;
  for (let index = 0; index < expected.length; index += 1) {
    const got = actual[index];
    const want = expected[index];
    if (!got || !want || got.attachmentId !== want.attachmentId || got.createdAt !== want.createdAt) return false;
    if (got.workflow.id !== want.workflow.id || got.workflow.name !== want.workflow.name) return false;
    const gotFolder = got.workflow.folder;
    const wantFolder = want.workflow.folder;
    if ((gotFolder === null) !== (wantFolder === null)) return false;
    if (gotFolder && wantFolder && (gotFolder.id !== wantFolder.id || gotFolder.name !== wantFolder.name)) return false;
  }
  return true;
}

const outputs = [
  { attachmentId: "att-1", workflowId: "wf-1", endedAt: "2026-01-01T00:00:00.000Z" },
  { attachmentId: "att-2", workflowId: "wf-2", endedAt: null },
  { attachmentId: "att-1", workflowId: "wf-2", endedAt: "2026-02-02T00:00:00.000Z" },
  { attachmentId: "att-3", workflowId: "wf-missing", endedAt: "2026-03-03T00:00:00.000Z" },
  { attachmentId: "att-4", workflowId: "wf-3", endedAt: "2026-04-04T00:00:00.000Z" },
];
const workflows = [
  { id: "wf-1", title: "First workflow" },
  { id: "wf-2", title: "Second workflow" },
  { id: "wf-3", title: "Third workflow" },
];
const folders = [
  { id: "folder-1", name: "Folder One" },
  { id: "folder-2", name: "Folder Two" },
];
const placement: Record<string, string> = { "wf-1": "folder-1", "wf-2": "folder-missing" };

const expectedMain: WorkflowFileOwnerEntry[] = [
  {
    attachmentId: "att-1",
    workflow: { id: "wf-1", name: "First workflow", folder: { id: "folder-1", name: "Folder One" } },
    createdAt: "2026-01-01T00:00:00.000Z",
  },
  {
    attachmentId: "att-2",
    workflow: { id: "wf-2", name: "Second workflow", folder: null },
    createdAt: null,
  },
  {
    attachmentId: "att-4",
    workflow: { id: "wf-3", name: "Third workflow", folder: null },
    createdAt: "2026-04-04T00:00:00.000Z",
  },
];

record(
  "main:first-wins-unknown-skipped-folder",
  sameOwners(workflowFileOwnersNative(outputs, workflows, folders, placement, 255), expectedMain),
  workflowFileOwnersNative(outputs, workflows, folders, placement, 255) !== undefined,
);

record(
  "truncate:title-and-folder-names",
  sameOwners(
    workflowFileOwnersNative(
      [{ attachmentId: "att-1", workflowId: "wf-1", endedAt: null }],
      [{ id: "wf-1", title: "abcdefghij" }],
      [{ id: "folder-1", name: "klmnopqrst" }],
      { "wf-1": "folder-1" },
      4,
    ),
    [
      {
        attachmentId: "att-1",
        workflow: { id: "wf-1", name: "abcd", folder: { id: "folder-1", name: "klmn" } },
        createdAt: null,
      },
    ],
  ),
  true,
);

record(
  "duplicate-workflows:last-wins",
  sameOwners(
    workflowFileOwnersNative(
      [{ attachmentId: "att-1", workflowId: "wf-1", endedAt: null }],
      [
        { id: "wf-1", title: "Old title" },
        { id: "wf-1", title: "New title" },
      ],
      [],
      {},
      255,
    ),
    [
      {
        attachmentId: "att-1",
        workflow: { id: "wf-1", name: "New title", folder: null },
        createdAt: null,
      },
    ],
  ),
  true,
);

record("empty-workflows", sameOwners(workflowFileOwnersNative(outputs, [], folders, placement, 255), []), true);

record(
  "nonascii",
  sameOwners(
    workflowFileOwnersNative(
      [{ attachmentId: "att-1", workflowId: "wf-1", endedAt: null }],
      [{ id: "wf-1", title: "Café workflow" }],
      [],
      {},
      255,
    ),
    [{ attachmentId: "att-1", workflow: { id: "wf-1", name: "Café workflow", folder: null }, createdAt: null }],
  ),
  true,
);

record(
  "fractional-limit-fallback",
  workflowFileOwnersNative(outputs, workflows, folders, placement, 1.5) === undefined,
  false,
);

{
  let outputCalls = 0;
  let workflowCalls = 0;
  const folderArgs: string[][] = [];
  const owners = workflowFileOwners({
    outputs: () => {
      outputCalls += 1;
      return outputs;
    },
    workflows: () => {
      workflowCalls += 1;
      return workflows;
    },
    folders: (workflowIds) => {
      folderArgs.push([...workflowIds]);
      return { revision: 1, folders, placement };
    },
  });
  const wiredOwners = [...owners.entries()].map(([attachmentId, owner]) => ({ attachmentId, ...owner }));
  record(
    "wired:main-mapping",
    outputCalls === 1 &&
      workflowCalls === 1 &&
      JSON.stringify(folderArgs) === JSON.stringify([["wf-1", "wf-2", "wf-3"]]) &&
      sameOwners(wiredOwners, expectedMain),
    true,
  );
}

{
  let workflowCalls = 0;
  let folderCalls = 0;
  const owners = workflowFileOwners({
    outputs: () => [],
    workflows: () => {
      workflowCalls += 1;
      return workflows;
    },
    folders: () => {
      folderCalls += 1;
      return { revision: 1, folders, placement };
    },
  });
  record("wired:empty-outputs-short-circuit", owners.size === 0 && workflowCalls === 0 && folderCalls === 0, true);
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
  throw new Error(`${report.failed} workflow file owners case(s) differ. See ${join(outDir, "report.json")}`);
}
