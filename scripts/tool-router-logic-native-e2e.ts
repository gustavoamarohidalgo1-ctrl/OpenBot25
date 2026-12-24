import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "tool-router-logic-native-e2e");
mkdirSync(outDir, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ ...payload, op: `toolRouterLogic.${String(payload.op)}` }))),
  );
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

check("decode-message", () => {
  assert.strictEqual(
    call({
      op: "decodeMessage",
      value: { $m: { k: "t", key: "channelSendInChannel" } },
    }),
    "Use channel_assign or channel_transfer for channel work.",
  );
  assert.strictEqual(
    call({ op: "decodeMessage", value: { $m: { k: "f", key: "empty" } } }),
    "title and text must not be empty.",
  );
  assert.strictEqual(
    call({ op: "decodeMessage", value: { $m: { k: "s", key: "error.agent.toolRequestInvalid" } } }),
    "Invalid tool discovery arguments. Use the declared schema and an original qualified tool name.",
  );
  assert.strictEqual(
    call({
      op: "decodeMessage",
      value: { $m: { k: "s", key: "status.agent.screenCaptureRegion", x: 1, y: 2, width: 30, height: 40 } },
    }),
    "Capture the screen area at 1, 2, 30 × 40 points and send the image to the agent's model.",
  );
  assert.deepStrictEqual(call({ op: "decodeMessage", value: { text: "ok", items: [1, true, null] } }), {
    text: "ok",
    items: [1, true, null],
  });
});

check("decoders", () => {
  assert.deepStrictEqual(call({ op: "decodeStringArray", value: ["a", "b"] }), ["a", "b"]);
  assert.deepStrictEqual(call({ op: "decodeRoutinePause", value: null }), null);
  assert.deepStrictEqual(
    call({ op: "decodeRoutinePause", value: { agentId: "a", routineId: "r", scheduledFor: "t" } }),
    { agentId: "a", routineId: "r", scheduledFor: "t" },
  );
});

check("sent-delivery", () => {
  const delivery = {
    id: "d1",
    recipientAgentId: "a2",
    status: "queued",
    position: 1,
    createdAt: "2026-01-01T00:00:00.000Z",
  };
  assert.deepStrictEqual(call({ op: "sentDelivery", delivery, steer: "steered" }), {
    ...delivery,
    status: "running",
    position: null,
    outcome: "steered",
  });
  assert.deepStrictEqual(call({ op: "sentDelivery", delivery, steer: "recipient-queues" }), {
    ...delivery,
    outcome: "queued",
    queuedBecause: "recipient-queues",
    note: "The recipient's While working setting is Queue, so the message waits for its next turn. The user can set it to Steer.",
  });
  assert.deepStrictEqual(call({ op: "sentDelivery", delivery, steer: "unsteerable" }), {
    ...delivery,
    outcome: "queued",
    queuedBecause: "unsteerable",
  });
  assert.deepStrictEqual(call({ op: "sentDelivery", delivery, steer: "other" }), {
    ...delivery,
    outcome: "queued",
  });
  assert.deepStrictEqual(call({ op: "sentDelivery", delivery: { ...delivery, status: "running" }, steer: "idle" }), {
    ...delivery,
    status: "running",
  });
});

check("recent-errors", () => {
  const messageAt = Date.parse("2026-01-01T00:01:00.000Z");
  const stepAt = Date.parse("2026-01-01T00:00:59.000Z");
  const failureAt = messageAt + 100;
  const rows = call<readonly { readonly at: number; readonly text: string }[]>({
    op: "recentErrors",
    since: messageAt - 60_000,
    messages: [
      {
        createdAt: "2026-01-01T00:01:00.000Z",
        trace: {
          steps: [
            { failed: true, error: "boom", text: "run  it", startedAt: "2026-01-01T00:00:59.000Z" },
            { failed: true, error: "skip", command: "x", startedAt: "2026-01-01T00:00:59.000Z" },
            { failed: false, error: "skip", startedAt: "2026-01-01T00:00:59.000Z" },
          ],
        },
      },
      {
        createdAt: "2025-01-01T00:00:00.000Z",
        trace: { steps: [{ failed: true, error: "old" }] },
      },
    ],
    failures: [{ at: failureAt, text: " failed\n again " }],
  });
  assert.deepStrictEqual(rows, [
    { at: stepAt, text: "run it: boom" },
    { at: failureAt, text: "failed again" },
  ]);
});

check("approval-and-sync", () => {
  assert.deepStrictEqual(
    call({ op: "approvalObject", requestId: 1, agentId: "a", threadId: "t", turnId: "u", reason: "r" }),
    {
      requestId: 1,
      agentId: "a",
      threadId: "t",
      turnId: "u",
      kind: "permissions",
      command: null,
      cwd: null,
      reason: "r",
      grantRoot: null,
      permissions: null,
    },
  );
  const rows = call<DynamicRecord[]>({
    op: "syncRows",
    prompts: [
      {
        id: "p1",
        agentId: "a",
        publicThreadId: "t",
        turnId: "u",
        responseKind: "ui-block",
        params: { threadId: "th", turnId: "tu" },
        saving: false,
        detachedAt: 5,
        provider: "codex",
        hasAutoAnswer: true,
        hasDetach: false,
        clientMatches: true,
      },
    ],
    approvals: [
      {
        id: "a1",
        method: "m",
        approval: { agentId: "a", threadId: "t", turnId: "u" },
        params: { permissions: { x: 1 } },
        ownerOnly: true,
        hasMedia: true,
        mediaModels: ["m1"],
        hasCreditsHold: true,
        creditsHoldCall: "c",
        ownerCall: { waiting: false, providerRequestId: 2 },
        clientMatches: false,
      },
    ],
    takeovers: [
      {
        requestId: "r1",
        providerRequestId: 3,
        request: { agentId: "a", threadId: "t", turnId: "u", tabId: "tab", reason: "sign-in-blocked" },
        params: { threadId: "th", turnId: "tu", tool: "request_takeover" },
        submitting: false,
        released: { taskId: "k" },
        hasSecret: true,
        clientMatches: true,
      },
    ],
  });
  assert.ok(Array.isArray(rows[0]) && rows[0].length === 1);
  assert.ok(Array.isArray(rows[1]) && rows[1].length === 1);
  assert.ok(Array.isArray(rows[2]) && rows[2].length === 1);
  const prompt = rows[0][0];
  const approval = rows[1][0];
  const takeover = rows[2][0];
  assert.ok(
    Array.isArray(prompt) &&
      prompt[0] === "p1" &&
      prompt[8] === false &&
      prompt[9] === 5 &&
      prompt[11] === true &&
      prompt[14] === true,
  );
  assert.ok(Array.isArray(approval) && approval[0] === "a1" && approval[9] === true && approval[16] === false);
  assert.ok(
    Array.isArray(takeover) &&
      takeover[0] === "r1" &&
      takeover[17] === false &&
      takeover[18] === true &&
      takeover[19] === true,
  );
});

check("profile-and-agent", () => {
  assert.deepStrictEqual(
    call({
      op: "profileOwnChoice",
      target: {
        provider: "codex",
        model: "gpt",
        providerAccountId: "acct",
        usageLimitReturn: { provider: "codex", model: "old" },
      },
      runtime: {},
      hasProviderAccountId: true,
      providerAccountId: null,
    }),
    { provider: "codex", model: "gpt" },
  );
  const input = call<DynamicRecord>({
    op: "updateProfileInput",
    args: { agentId: "a", name: "N", avatarHue: 10, providerAccountId: "acct" },
    runtime: { provider: "codex", model: "gpt" },
    hasBackups: true,
    backups: [{ provider: "codex", model: "m" }],
    restriction: { access: "workspace" },
  });
  assert.strictEqual(input.name, "N");
  assert.deepStrictEqual(input.backupModels, [{ provider: "codex", model: "m" }]);
  assert.strictEqual(input.providerAccountId, "acct");
  assert.strictEqual(input.access, "workspace");

  const response = call<{ readonly success: boolean; readonly contentItems: readonly { readonly text?: string }[] }>({
    op: "updateProfileResponse",
    updated: { id: "a", name: "N", provider: "codex", model: "gpt", avatarHue: 10 },
    reasoning: { reasoningEffort: "high" },
    accountSetup: { providerAccountId: "acct" },
    access: "full",
    computerUse: true,
  });
  assert.strictEqual(response.success, true);
  const text = response.contentItems[0]?.text ?? "";
  assert.ok(text.includes('"reasoningEffort":"high"') && text.includes('"computerUse":true'));
});

check("create-agent-and-read", () => {
  assert.deepStrictEqual(
    call({
      op: "createAgentInput",
      args: { name: "A", description: "D", initialMessage: "Hi" },
      avatarSeed: "seed",
      avatarHue: 20,
      requested: { provider: "codex", id: "gpt" },
      reasoningEffort: "high",
      inherited: true,
      callerProviderAccountId: "acct",
    }),
    {
      name: "A",
      description: "D",
      initialMessage: "Hi",
      avatarSeed: "seed",
      avatarHue: 20,
      provider: "codex",
      model: "gpt",
      reasoningEffort: "high",
      providerAccountId: "acct",
    },
  );
  assert.strictEqual(
    call({
      op: "createAgentUpdateInput",
      agentId: "a",
      hasTitle: false,
      title: null,
      hasLateEffort: false,
      lateEffort: null,
      limits: {},
    }),
    null,
  );
  assert.deepStrictEqual(
    call({
      op: "createAgentUpdateInput",
      agentId: "a",
      hasTitle: true,
      title: "T",
      hasLateEffort: true,
      lateEffort: "high",
      limits: { computerUse: false },
    }),
    { agentId: "a", title: "T", reasoningEffort: "high", computerUse: false },
  );
  const created = call<{ readonly success: boolean; readonly contentItems: readonly { readonly text?: string }[] }>({
    op: "createAgentResponse",
    created: { id: "a", name: "A" },
    foldersAdded: ["/a"],
    folderNotes: ["note"],
  });
  assert.strictEqual(created.success, true);
  const createdText = created.contentItems[0]?.text ?? "";
  assert.ok(createdText.includes('"foldersAdded":["/a"]') && createdText.includes('"foldersNotAdded":["note"]'));

  const payload = call<DynamicRecord>({
    op: "readAgentPayload",
    agent: { id: "a", name: "A", title: "T", description: "D", provider: "codex", model: "gpt", notifications: true },
    reasoning: { reasoningEffort: "high" },
    accountSetup: { providerAccountId: "acct" },
    access: "workspace",
    permissions: "ask",
    permissionLevels: ["ask"],
    computerUse: true,
    computerUseReady: false,
    computerUseMissingPermissions: ["Screen Recording"],
    browserFields: { browserProfile: "p" },
    skills: [{ skillId: "s", name: "S", origin: null, enabled: true, state: "ok", installedVersion: "1" }],
    skillsError: null,
    routines: [{ id: "r", name: "R", active: true, trigger: { schedule: "daily", nextRunAt: null } }],
    mcpServers: [{ name: "m", transport: "stdio" }],
  });
  assert.strictEqual(payload.id, "a");
  assert.deepStrictEqual(payload.skills, [
    { skillId: "s", name: "S", origin: "marketplace", enabled: true, state: "ok", installedVersion: "1" },
  ]);
  assert.deepStrictEqual(payload.routines, [{ id: "r", name: "R", active: true, schedule: "daily", nextRunAt: null }]);
});

check("feedback", () => {
  const prepared = call<DynamicRecord>({
    op: "feedbackPrepare",
    kind: "bug",
    title: "T",
    description: "D",
    reproduction: "R",
    area: "Browser",
    severity: "Data loss",
    type: "New feature",
    surface: "Phone app",
    sameAs: 0,
    foundBy: "agent",
  });
  assert.strictEqual(prepared.phoneReport, true);
  assert.strictEqual(prepared.sameAs, null);
  assert.strictEqual(prepared.foundBy, "agent");
  assert.deepStrictEqual(prepared.bug, {
    title: "T",
    description: "D",
    reproduction: "R",
    area: "Browser",
    severity: "Data loss",
  });
  const input = call<DynamicRecord>({
    op: "feedbackInput",
    idea: false,
    bug: prepared.bug,
    feature: prepared.feature,
    platform: "darwin",
    builtFromSource: true,
    version: "1",
    os: "macOS",
    providerFacts: { provider: "codex" },
    model: "gpt",
    effort: "high",
    host: null,
    surface: "Phone app",
    foundBy: "agent",
    recentErrors: "",
    sameAs: null,
  });
  assert.strictEqual(input.kind, "bug");
  assert.strictEqual(input.installSource, "Built from source");
  assert.strictEqual(input.provider, "codex");
  const approval = call<DynamicRecord>({
    op: "feedbackApprovalObject",
    requestId: 7,
    agentId: "a",
    threadId: "t",
    turnId: "u",
    idea: true,
    phoneReport: false,
    command: "cmd",
  });
  assert.strictEqual(approval.kind, "permissions");
  assert.strictEqual(approval.reason, "This becomes a public GitHub issue. Your name is not shown.");
});

check("history-and-agents", () => {
  assert.deepStrictEqual(
    call({
      op: "historyPlan",
      tool: "history_read",
      scopeThreadId: "s",
      taskIdPresent: true,
      ownConversation: false,
      browse: false,
    }),
    { fail: "threadNotFound" },
  );
  assert.deepStrictEqual(
    call({
      op: "historyPlan",
      tool: "history_search",
      scopeThreadId: "s",
      taskIdPresent: false,
      ownConversation: true,
      browse: false,
      args: { limit: 5 },
    }),
    { fail: null, mode: "searchAll", targetThreadId: "s", limit: 5 },
  );
  const rows = call<DynamicRecord[]>({
    op: "listAgentRows",
    agents: [
      {
        agent: { id: "a", name: "A", title: "T", description: "D" },
        queuedMessages: 2,
        working: true,
        startedAt: 1,
        lastEventAt: 2,
        deliveryMax: 3,
        waitingFor: ["approval"],
        openWaits: 4,
        hasOpenWaits: true,
      },
      {
        agent: { id: "b", name: "B", title: "", description: "" },
        queuedMessages: 0,
        working: false,
        startedAt: null,
        lastEventAt: null,
        deliveryMax: 0,
        waitingFor: [],
        openWaits: null,
        hasOpenWaits: false,
      },
    ],
  });
  assert.deepStrictEqual(rows[0], {
    id: "a",
    name: "A",
    title: "T",
    description: "D",
    queuedMessages: 2,
    working: true,
    startedAt: 1,
    lastEventAt: 2,
    deliveryMax: 3,
    waitingFor: ["approval"],
    openWaits: 4,
  });
  assert.ok(!Object.hasOwn(rows[1] ?? {}, "openWaits"));
});

check("send-message", () => {
  assert.deepStrictEqual(
    call({
      op: "sendMessageArgs",
      tool: "send_message",
      senderAgentId: "a",
      identifierLimit: 128,
      args: { recipientAgentIds: ["b"], paths: [], text: "Hi", expectsReply: false },
      knownIds: ["a", "b"],
    }),
    {
      ok: {
        recipientIds: ["b"],
        paths: [],
        replyReference: null,
        text: "Hi",
        hasExpectsReply: true,
        expectsReply: false,
      },
    },
  );
  assert.deepStrictEqual(
    call({ op: "sendMessageReply", replyReference: "x", replyTo: null, recipientIds: ["b"], turnDeliveries: [] }),
    {
      error:
        "replyToMessageId x names no message. Use the Message ID of the message that you answer, or leave replyToMessageId out.",
      answeredRequestIds: [],
    },
  );
  const enqueue = call<DynamicRecord>({
    op: "sendMessageEnqueue",
    senderAgentId: "a",
    requesterIds: [],
    recipientIds: ["b"],
    text: "Hi",
    paths: [],
    replyToMessageId: null,
    hasExpectsReply: false,
    expectsReply: null,
    messaging: null,
    messagingReturn: null,
    senderTaskId: null,
    taskId: null,
    idempotencyKey: "k",
  });
  assert.deepStrictEqual(enqueue, {
    sender: { kind: "agent", agentId: "a" },
    recipientAgentIds: ["b"],
    text: "Hi",
    sourcePaths: [],
    replyToMessageId: null,
    idempotencyKey: "k",
  });
});

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} tool router logic case(s) failed. See ${join(outDir, "report.json")}`);
}
