import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "agent-service-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

interface ModelOption {
  readonly provider: string;
  readonly id: string;
  readonly name: string;
  readonly defaultReasoningEffort: string;
  readonly supportedReasoningEfforts: readonly string[];
}

interface ValidateResult {
  readonly error:
    | { readonly kind: "modelUnavailable" }
    | { readonly kind: "refused"; readonly key: string }
    | { readonly kind: "error"; readonly message: string }
    | null;
  readonly requestedProvider: string | null;
  readonly previousAccount: string | null;
  readonly requestedAccount: string | null;
  readonly requireIdle: boolean;
  readonly requireIdleAfterAccount: boolean;
  readonly needsAccountCheck: boolean;
}

interface QueuedPlan {
  readonly action: "none" | "queued";
  readonly errorModel?: { readonly modelId: string; readonly provider: string } | null;
  readonly needsProvider?: boolean;
  readonly provider?: string;
  readonly pendingRuntime?: DynamicRecord;
  readonly usePin?: boolean;
}

interface WorkflowMediaPlan {
  readonly error: string | null;
  readonly model?: ModelOption;
  readonly effort?: string;
  readonly prompt?: string;
  readonly paths?: readonly string[];
}

interface AccountUpdate {
  readonly agentId: string;
  readonly backupModels?: DynamicRecord | null;
  readonly returnTo?: DynamicRecord;
}

let cases = 0;

const baseModels: readonly ModelOption[] = [
  {
    provider: "codex",
    id: "gpt-6",
    name: "GPT 6",
    defaultReasoningEffort: "medium",
    supportedReasoningEfforts: ["low", "medium", "high"],
  },
  {
    provider: "claude",
    id: "claude-haiku-5-5",
    name: "Haiku",
    defaultReasoningEffort: "medium",
    supportedReasoningEfforts: ["low", "high"],
  },
];

const merged = call<readonly ModelOption[]>({
  op: "agentServiceLogic.mergeAgentModels",
  models: baseModels,
  own: [
    baseModels[0],
    {
      provider: "codex",
      id: "gpt-7",
      name: "GPT 7",
      defaultReasoningEffort: "high",
      supportedReasoningEfforts: ["low", "high"],
    },
  ],
});
assert.deepEqual(
  merged.map((model) => model.id),
  ["gpt-6", "claude-haiku-5-5", "gpt-7"],
);
cases++;

const lowModel = call<ModelOption | null>({
  op: "agentServiceLogic.sideCodexModel",
  models: baseModels,
  defaultModel: "gpt-6",
});
assert.equal(lowModel?.id, "gpt-6");
assert.equal(lowModel?.defaultReasoningEffort, "low");
assert.equal(
  call<ModelOption | null>({
    op: "agentServiceLogic.sideCodexModel",
    models: baseModels,
    defaultModel: "missing",
  })?.id,
  "gpt-6",
);
assert.equal(
  call<ModelOption | null>({
    op: "agentServiceLogic.sideCodexModel",
    models: [baseModels[1]],
    defaultModel: "gpt-6",
  }),
  null,
);
cases += 3;

assert.equal(
  call<string | null>({
    op: "agentServiceLogic.liveVoiceAccountId",
    agentAccount: "default",
    planAccount: null,
    chosen: null,
  }),
  "default",
);
assert.equal(
  call<string | null>({
    op: "agentServiceLogic.liveVoiceAccountId",
    agentAccount: "a1",
    planAccount: "plan-1",
    chosen: "default",
  }),
  "a1",
);
assert.equal(
  call<string | null>({
    op: "agentServiceLogic.liveVoiceAccountId",
    agentAccount: "a1",
    planAccount: "plan-1",
    chosen: "chosen-1",
  }),
  "chosen-1",
);
assert.equal(
  call<string | null>({
    op: "agentServiceLogic.liveVoiceAccountId",
    agentAccount: null,
    planAccount: "plan-1",
    chosen: "default",
  }),
  "plan-1",
);
cases += 4;

assert.equal(
  call<string>({ op: "agentServiceLogic.channelCompactRefusal", candidates: [] }),
  "error.backend.channelCompactNoSession",
);
assert.equal(
  call<string>({
    op: "agentServiceLogic.channelCompactRefusal",
    candidates: [{ agentId: "a1", mayCompact: false, running: true }],
  }),
  "error.backend.channelCompactNotSupported",
);
assert.equal(
  call<string>({
    op: "agentServiceLogic.channelCompactRefusal",
    candidates: [{ agentId: "a1", mayCompact: true, running: false }],
  }),
  "error.backend.channelCompactProviderUnavailable",
);
assert.equal(
  call<string>({
    op: "agentServiceLogic.channelCompactRefusal",
    candidates: [{ agentId: "a1", mayCompact: true, running: true }],
  }),
  "error.backend.channelCompactUnavailable",
);
cases += 4;

const updates = call<readonly AccountUpdate[]>({
  op: "agentServiceLogic.accountReferenceUpdates",
  agents: [
    {
      id: "a1",
      backupModels: {
        automatic: true,
        order: [
          { provider: "codex", model: "gpt-6", providerAccountId: "gone" },
          { provider: "codex", model: "gpt-7", providerAccountId: "kept" },
        ],
      },
      usageLimitReturn: null,
    },
    {
      id: "a2",
      backupModels: null,
      usageLimitReturn: {
        provider: "codex",
        model: "gpt-6",
        providerAccountId: "gone",
        reasoningEffort: "high",
      },
    },
    {
      id: "a3",
      backupModels: {
        automatic: false,
        order: [{ provider: "codex", model: "gpt-6", providerAccountId: "gone" }],
      },
      usageLimitReturn: null,
    },
    { id: "a4", backupModels: null, usageLimitReturn: null },
  ],
  goneProvider: "codex",
  goneAccountId: "gone",
});
assert.deepEqual(
  updates.map((update) => update.agentId),
  ["a1", "a2", "a3"],
);
assert.deepEqual(updates[0]?.backupModels, {
  automatic: true,
  order: [{ provider: "codex", model: "gpt-7", providerAccountId: "kept" }],
});
assert.equal(updates[0]?.returnTo, undefined);
assert.deepEqual(updates[1]?.returnTo, {
  provider: "codex",
  model: "gpt-6",
  providerAccountId: "gone",
  reasoningEffort: "high",
});
assert.equal(updates[2]?.backupModels, null);
cases += 4;

assert.equal(
  call<string | null>({
    op: "agentServiceLogic.blockedBackups",
    backups: [
      { workspaceOnly: true, spent: true },
      { workspaceOnly: false, spent: true },
    ],
  }),
  "workspace-only",
);
assert.equal(
  call<string | null>({
    op: "agentServiceLogic.blockedBackups",
    backups: [{ workspaceOnly: false, spent: true }],
  }),
  "at-limit",
);
assert.equal(
  call<string | null>({
    op: "agentServiceLogic.blockedBackups",
    backups: [{ workspaceOnly: false, spent: false }],
  }),
  null,
);
assert.equal(call<string | null>({ op: "agentServiceLogic.blockedBackups", backups: [] }), null);
cases += 4;

assert.equal(
  call<{ readonly model: string; readonly reasoningEffort: string } | null>({
    op: "agentServiceLogic.modelForAccount",
    choice: {
      provider: "codex",
      model: "removed",
      providerAccountId: "a1",
      reasoningEffort: "high",
    },
    models: baseModels,
    currentModels: [
      {
        provider: "codex",
        id: "removed",
        name: "Removed",
        defaultReasoningEffort: "high",
        supportedReasoningEfforts: ["high"],
      },
    ],
    preference: { provider: "codex", model: "gpt-6" },
    defaultModel: "gpt-6",
  })?.model,
  "gpt-6",
);
assert.equal(
  call<{ readonly model: string; readonly reasoningEffort: string } | null>({
    op: "agentServiceLogic.modelForAccount",
    choice: { provider: "codex", model: "gpt-6", reasoningEffort: "high" },
    models: baseModels,
    currentModels: baseModels,
    preference: { provider: "codex", model: "gpt-6" },
    defaultModel: "gpt-6",
  }),
  null,
);
assert.equal(
  call<{ readonly model: string; readonly reasoningEffort: string } | null>({
    op: "agentServiceLogic.modelForAccount",
    choice: { provider: "codex", model: "missing", reasoningEffort: "high" },
    models: baseModels,
    currentModels: [],
    preference: { provider: "codex", model: "gpt-6" },
    defaultModel: "gpt-6",
  }),
  null,
);
assert.deepEqual(
  call<{ readonly model: string; readonly reasoningEffort: string } | null>({
    op: "agentServiceLogic.modelForAccount",
    choice: {
      provider: "claude",
      model: "removed",
      reasoningEffort: "high",
    },
    models: baseModels,
    currentModels: [
      {
        provider: "claude",
        id: "removed",
        name: "Removed",
        defaultReasoningEffort: "high",
        supportedReasoningEfforts: ["high"],
      },
    ],
    preference: { provider: "claude", model: "missing" },
    defaultModel: "claude-haiku-5-5",
  }),
  { model: "claude-haiku-5-5", reasoningEffort: "high" },
);
cases += 4;

assert.equal(
  call<string>({
    op: "agentServiceLogic.moveInputReasoning",
    models: baseModels,
    provider: "codex",
    model: "gpt-6",
    reasoningEffort: "high",
  }),
  "high",
);
assert.equal(
  call<string>({
    op: "agentServiceLogic.moveInputReasoning",
    models: baseModels,
    provider: "codex",
    model: "gpt-6",
    reasoningEffort: "ultra",
  }),
  "medium",
);
assert.equal(
  call<string>({
    op: "agentServiceLogic.moveInputReasoning",
    models: baseModels,
    provider: "codex",
    model: "missing",
    reasoningEffort: "ultra",
  }),
  "ultra",
);
cases += 3;

const previousAgent = {
  id: "a1",
  provider: "codex",
  model: "gpt-6",
  reasoningEffort: "medium",
  providerAccountId: "old",
  access: "workspace",
};

const valid = call<ValidateResult>({
  op: "agentServiceLogic.updateAgentValidate",
  input: { agentId: "a1", provider: "codex", model: "gpt-7" },
  previous: previousAgent,
  previousProvider: "codex",
  previousAccount: "old",
  modelProvider: "codex",
  poolAccount: null,
  requestedModel: baseModels[0],
  workspaceUnavailable: [["codex", false]],
  move: null,
  queueWhileBusy: false,
});
assert.equal(valid.error, null);
assert.equal(valid.requestedProvider, "codex");
assert.equal(valid.previousAccount, "old");
assert.equal(valid.requestedAccount, "old");
assert.equal(valid.requireIdle, false);
assert.equal(valid.requireIdleAfterAccount, false);
assert.equal(valid.needsAccountCheck, false);
cases++;

const missingModel = call<ValidateResult>({
  op: "agentServiceLogic.updateAgentValidate",
  input: { agentId: "a1", model: "missing" },
  previous: previousAgent,
  previousProvider: "codex",
  previousAccount: "old",
  modelProvider: "codex",
  poolAccount: null,
  requestedModel: null,
  workspaceUnavailable: [],
  move: null,
  queueWhileBusy: true,
});
assert.deepEqual(missingModel.error, { kind: "modelUnavailable" });
cases++;

const mismatch = call<ValidateResult>({
  op: "agentServiceLogic.updateAgentValidate",
  input: { agentId: "a1", provider: "claude", model: "gpt-6" },
  previous: null,
  previousProvider: null,
  previousAccount: null,
  modelProvider: "claude",
  poolAccount: null,
  requestedModel: baseModels[0],
  workspaceUnavailable: [],
  move: null,
  queueWhileBusy: true,
});
assert.deepEqual(mismatch.error, { kind: "refused", key: "error.agent.modelProviderMismatch" });
cases++;

const workspaceRefused = call<ValidateResult>({
  op: "agentServiceLogic.updateAgentValidate",
  input: { agentId: "a1", provider: "claude", model: "claude-haiku-5-5", access: "workspace" },
  previous: previousAgent,
  previousProvider: "codex",
  previousAccount: "old",
  modelProvider: "claude",
  poolAccount: null,
  requestedModel: baseModels[1],
  workspaceUnavailable: [["claude", true]],
  move: null,
  queueWhileBusy: true,
});
assert.deepEqual(workspaceRefused.error, { kind: "refused", key: "error.agent.workspaceOnlyMacOnly" });
cases++;

const nonAtomic = call<ValidateResult>({
  op: "agentServiceLogic.updateAgentValidate",
  input: { agentId: "a1", provider: "claude" },
  previous: previousAgent,
  previousProvider: "codex",
  previousAccount: "old",
  modelProvider: "claude",
  poolAccount: null,
  requestedModel: null,
  workspaceUnavailable: [["claude", false]],
  move: null,
  queueWhileBusy: true,
});
assert.deepEqual(nonAtomic.error, {
  kind: "error",
  message: "Changing provider requires an atomic provider and model selection.",
});
cases++;

const accountChange = call<ValidateResult>({
  op: "agentServiceLogic.updateAgentValidate",
  input: { agentId: "a1", providerAccountId: "new" },
  previous: previousAgent,
  previousProvider: "codex",
  previousAccount: "old",
  modelProvider: "codex",
  poolAccount: null,
  requestedModel: null,
  workspaceUnavailable: [["codex", false]],
  move: null,
  queueWhileBusy: false,
});
assert.equal(accountChange.error, null);
assert.equal(accountChange.requestedAccount, "new");
assert.equal(accountChange.requireIdle, false);
assert.equal(accountChange.requireIdleAfterAccount, true);
assert.equal(accountChange.needsAccountCheck, true);
cases++;

const providerChange = call<ValidateResult>({
  op: "agentServiceLogic.updateAgentValidate",
  input: { agentId: "a1", provider: "claude", model: "claude-haiku-5-5" },
  previous: previousAgent,
  previousProvider: "codex",
  previousAccount: "old",
  modelProvider: "claude",
  poolAccount: null,
  requestedModel: baseModels[1],
  workspaceUnavailable: [["claude", false]],
  move: null,
  queueWhileBusy: false,
});
assert.equal(providerChange.error, null);
assert.equal(providerChange.requestedProvider, "claude");
assert.equal(providerChange.requestedAccount, null);
assert.equal(providerChange.requireIdle, true);
assert.equal(providerChange.requireIdleAfterAccount, true);
cases++;

const queued = {
  provider: "codex",
  model: "gpt-6",
  reasoningEffort: "medium",
};
const queuedPlan = call<QueuedPlan>({
  op: "agentServiceLogic.updateAgentQueuedPlan",
  queueable: true,
  runtimeFields: true,
  providerBound: false,
  previous: previousAgent,
  previousProvider: "codex",
  queued,
  input: { agentId: "a1", model: "gpt-6", reasoningEffort: "ultra" },
  requestedModel: baseModels[0],
  poolAccount: null,
  queuedModels: baseModels,
  pooledQueued: false,
  pin: { pinnedAccountId: null },
});
assert.equal(queuedPlan.action, "queued");
assert.equal(queuedPlan.errorModel, null);
assert.equal(queuedPlan.needsProvider, true);
assert.equal(queuedPlan.provider, "codex");
assert.equal(queuedPlan.usePin, false);
assert.deepEqual(queuedPlan.pendingRuntime, {
  provider: "codex",
  model: "gpt-6",
  reasoningEffort: "medium",
});
cases++;

const queuedError = call<QueuedPlan>({
  op: "agentServiceLogic.updateAgentQueuedPlan",
  queueable: true,
  runtimeFields: true,
  providerBound: false,
  previous: previousAgent,
  previousProvider: "codex",
  queued,
  input: { agentId: "a1", model: "missing" },
  requestedModel: {
    provider: "codex",
    id: "missing",
    name: "Missing",
    defaultReasoningEffort: "medium",
    supportedReasoningEfforts: ["medium"],
  },
  poolAccount: null,
  queuedModels: baseModels,
  pooledQueued: false,
  pin: { pinnedAccountId: null },
});
assert.equal(queuedError.action, "queued");
assert.deepEqual(queuedError.errorModel, { modelId: "missing", provider: "codex" });
cases++;

const pooledQueued = call<QueuedPlan>({
  op: "agentServiceLogic.updateAgentQueuedPlan",
  queueable: true,
  runtimeFields: true,
  providerBound: false,
  previous: previousAgent,
  previousProvider: "codex",
  queued,
  input: { agentId: "a1", model: "gpt-7" },
  requestedModel: {
    provider: "codex",
    id: "gpt-7",
    name: "GPT 7",
    defaultReasoningEffort: "high",
    supportedReasoningEfforts: ["high"],
  },
  poolAccount: "pooled",
  queuedModels: baseModels,
  pooledQueued: true,
  pin: { pinnedAccountId: "pooled" },
});
assert.equal(pooledQueued.action, "queued");
assert.equal(pooledQueued.usePin, true);
assert.deepEqual(pooledQueued.pendingRuntime, {
  provider: "codex",
  model: "gpt-7",
  reasoningEffort: "high",
});
cases++;

const queuedNone = call<QueuedPlan>({
  op: "agentServiceLogic.updateAgentQueuedPlan",
  queueable: true,
  runtimeFields: true,
  providerBound: false,
  previous: previousAgent,
  previousProvider: "codex",
  queued,
  input: { agentId: "a1", providerAccountId: "new" },
  requestedModel: null,
  poolAccount: null,
  queuedModels: baseModels,
  pooledQueued: false,
  pin: { pinnedAccountId: null },
});
assert.equal(queuedNone.action, "none");
cases++;

assert.deepEqual(
  call<DynamicRecord>({
    op: "agentServiceLogic.updateAgentHandoverRuntime",
    previous: previousAgent,
    input: { agentId: "a1", reasoningEffort: "low" },
    requestedProvider: "claude",
    requestedModel: baseModels[1],
    requestedAccount: "acc-1",
  }),
  {
    provider: "claude",
    model: "claude-haiku-5-5",
    reasoningEffort: "low",
    providerAccountId: "acc-1",
  },
);
assert.deepEqual(
  call<DynamicRecord>({
    op: "agentServiceLogic.updateAgentHandoverRuntime",
    previous: {
      ...previousAgent,
      pendingRuntime: { provider: "codex", model: "gpt-6", reasoningEffort: "high" },
    },
    input: { agentId: "a1" },
    requestedProvider: "codex",
    requestedModel: null,
    requestedAccount: null,
  }),
  { provider: "codex", model: "gpt-6", reasoningEffort: "high" },
);
cases += 2;

assert.deepEqual(
  call<DynamicRecord>({
    op: "agentServiceLogic.modelSwitchMarkerArgs",
    previous: previousAgent,
    leaving: true,
    failingOver: true,
    spentBalance: true,
    unlicensed: false,
    providerErrorSwitch: true,
  }),
  { reason: "provider-error", held: "spent", failedOver: true },
);
assert.deepEqual(
  call<DynamicRecord>({
    op: "agentServiceLogic.modelSwitchMarkerArgs",
    previous: previousAgent,
    leaving: true,
    failingOver: false,
    spentBalance: false,
    unlicensed: true,
    providerErrorSwitch: false,
  }),
  { reason: "usage-limit", held: "unlicensed", failedOver: false },
);
assert.deepEqual(
  call<DynamicRecord>({
    op: "agentServiceLogic.modelSwitchMarkerArgs",
    previous: {
      ...previousAgent,
      usageLimitReturn: { provider: "codex", model: "gpt-6", reasoningEffort: "medium", cause: "provider-error" },
    },
    leaving: false,
    failingOver: false,
    spentBalance: false,
    unlicensed: false,
    providerErrorSwitch: false,
  }),
  { reason: "provider-error-ended", held: null, failedOver: false },
);
cases += 3;

const workflowBase = {
  provider: "codex",
  kind: "image",
  model: "gpt-6",
  account: null,
  prompt: "Draw a cat",
  specs: { transparent: false },
};
const workflowPlan = call<WorkflowMediaPlan>({
  op: "agentServiceLogic.workflowMediaGenericPlan",
  input: workflowBase,
  mediaText: "media text",
  images: [
    { role: "image", path: "/tmp/a.png" },
    { role: "image", path: "/tmp/a.png" },
    { role: "video", path: "/tmp/b.png" },
  ],
  available: baseModels,
  preference: { provider: "codex", model: "gpt-6" },
  defaultModel: "gpt-6",
  accounts: [],
  stopping: false,
  busy: false,
});
assert.equal(workflowPlan.error, null);
assert.equal(workflowPlan.model?.id, "gpt-6");
assert.equal(workflowPlan.effort, "low");
assert.equal(workflowPlan.prompt, "Draw a cat\n\nmedia text");
assert.deepEqual(workflowPlan.paths, ["/tmp/a.png", "/tmp/b.png"]);
cases++;

assert.deepEqual(
  call<WorkflowMediaPlan>({
    op: "agentServiceLogic.workflowMediaGenericPlan",
    input: workflowBase,
    mediaText: "",
    images: [],
    available: baseModels,
    preference: { provider: "codex", model: "gpt-6" },
    defaultModel: "gpt-6",
    accounts: [],
    stopping: true,
    busy: false,
  }),
  { error: "error.backend.shuttingDown" },
);
assert.deepEqual(
  call<WorkflowMediaPlan>({
    op: "agentServiceLogic.workflowMediaGenericPlan",
    input: workflowBase,
    mediaText: "",
    images: [],
    available: baseModels,
    preference: { provider: "codex", model: "gpt-6" },
    defaultModel: "gpt-6",
    accounts: [],
    stopping: false,
    busy: true,
  }),
  { error: "error.workflow.modelBusy" },
);
assert.deepEqual(
  call<WorkflowMediaPlan>({
    op: "agentServiceLogic.workflowMediaGenericPlan",
    input: { ...workflowBase, account: "missing" },
    mediaText: "",
    images: [],
    available: baseModels,
    preference: { provider: "codex", model: "gpt-6" },
    defaultModel: "gpt-6",
    accounts: ["other"],
    stopping: false,
    busy: false,
  }),
  { error: "error.provider.accountNotFound" },
);
assert.deepEqual(
  call<WorkflowMediaPlan>({
    op: "agentServiceLogic.workflowMediaGenericPlan",
    input: { ...workflowBase, provider: "grok" },
    mediaText: "",
    images: [],
    available: baseModels,
    preference: { provider: "grok", model: null },
    defaultModel: "grok-image",
    accounts: [],
    stopping: false,
    busy: false,
  }),
  { error: "error.provider.noModel" },
);
const fallbackPlan = call<WorkflowMediaPlan>({
  op: "agentServiceLogic.workflowMediaGenericPlan",
  input: { ...workflowBase, prompt: "", account: "acc" },
  mediaText: "",
  images: [],
  available: baseModels,
  preference: { provider: "claude", model: "claude-haiku-5-5" },
  defaultModel: "missing",
  accounts: ["acc"],
  stopping: false,
  busy: false,
});
assert.equal(fallbackPlan.error, null);
assert.equal(fallbackPlan.model?.id, "gpt-6");
assert.equal(fallbackPlan.prompt, "");
cases += 5;

const report = { ok: true, cases };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
