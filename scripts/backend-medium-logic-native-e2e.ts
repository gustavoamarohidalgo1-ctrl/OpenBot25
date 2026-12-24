import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "backend-medium-logic-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `backendMediumLogic.${op}`, ...payload }))),
  );
}

function flow<T>(op: string, payload: DynamicRecord = {}): T {
  return requireNative(
    nativeDocument<T>("json", JSON.stringify(bridgeValue({ op: `messagingThreadsFlow.${op}`, ...payload }))),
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
  } catch (error) {
    pass = false;
    process.stderr.write(`${name}: ${error instanceof Error ? error.message : String(error)}\n`);
  }
  results.push({ name, pass });
}

check("media-catalog-distinct-entries", () => {
  const entries = [
    { model: { id: "m1", name: "Zoom", providerModel: "zoom-v1" }, plan: { a: 1 } },
    { model: { id: "m2", name: "Zoom", providerModel: "zoom-v2" }, plan: { a: 2 } },
    { model: { id: "m3", name: "Solo" }, plan: { a: 3 } },
  ];
  const mapped = call<typeof entries>("mediaCatalogDistinctEntries", { e: entries });
  assert.equal(mapped[0]?.model.name, "Zoom · zoom-v1");
  assert.equal(mapped[1]?.model.name, "Zoom · zoom-v2");
  assert.equal(mapped[2]?.model.name, "Solo");
  assert.deepEqual(mapped[0]?.plan, { a: 1 });
});

check("media-catalog-price-plan", () => {
  const model = {
    id: "sunra-x",
    provider: "sunra",
    providerModel: "x",
    name: "X",
    maker: "M",
    kinds: ["video"],
    aspects: ["16:9", "9:16"],
    durations: [5, 10, 15],
    defaultDuration: 5,
    resolutions: ["720p", "1080p"],
    transparent: false,
    options: [{ name: "mode", kind: "choice", values: ["fast", "slow"], default: "fast" }],
  };
  const plan = call<{ m: string; s: DynamicRecord; k: string }>("mediaCatalogPricePlan", {
    u: "https://login",
    m: model,
    r: {
      k: "video",
      a: "9:16",
      d: 8,
      r: "1080p",
      t: false,
      o: [{ name: "mode", value: "slow" }],
    },
  });
  assert.equal(plan.m, "x");
  assert.deepEqual(plan.s, {
    aspect: "9:16",
    duration: 10,
    resolution: "1080p",
    transparent: false,
    size: null,
    options: [{ name: "mode", value: "slow" }],
  });
  assert.equal(
    plan.k,
    JSON.stringify([
      "https://login",
      "sunra-x",
      "video",
      "9:16",
      10,
      "1080p",
      false,
      [{ name: "mode", value: "slow" }],
    ]),
  );
  const image = call<{ s: DynamicRecord }>("mediaCatalogPricePlan", {
    u: "https://login",
    m: {
      id: "img-1",
      providerModel: "img",
      kinds: ["image"],
      aspects: ["1:1", "16:9"],
      resolutions: ["1K", "2K"],
      transparent: true,
    },
    r: { k: "image", a: "4:3", d: 6, r: null, t: true, o: null },
  });
  assert.deepEqual(image.s, {
    aspect: "1:1",
    duration: 6,
    resolution: "1K",
    transparent: true,
    size: null,
    options: [],
  });
  const fallback = call<{ s: DynamicRecord }>("mediaCatalogPricePlan", {
    u: "https://login",
    m: { id: "video-default", kinds: ["video"] },
    r: { k: "video", a: "16:9", d: 6, r: null, t: false, o: null },
  });
  assert.equal(fallback.s.resolution, "720p");
});

check("conversation-marker-filter", () => {
  assert.equal(
    call<string>("conversationMarkerFilter", { a: false, b: false, c: false, d: false, e: false }),
    "AND COALESCE(item_type, '') NOT IN ('agent_welcome', 'channel_resume')",
  );
  assert.equal(
    call<string>("conversationMarkerFilter", { a: true, b: true, c: true, d: true, e: true }),
    [
      "AND COALESCE(item_type, '') NOT IN ('agent_welcome', 'channel_resume')",
      "AND COALESCE(item_type, '') NOT LIKE 'skill-event:%' AND COALESCE(item_type, '') NOT LIKE 'routine-event:%' AND COALESCE(item_type, '') NOT LIKE 'marketplace-suggestion:%'",
      "AND COALESCE(item_type, '') NOT LIKE 'routine-run-event:%'",
      "AND COALESCE(item_type, '') NOT LIKE 'hosted-site-event:%'",
      "AND COALESCE(item_type, '') != 'routine_quiet_answer'",
      "AND COALESCE(item_type, '') NOT LIKE 'setting-link:%'",
    ].join("\n"),
  );
});

check("conversation-running-turns", () => {
  const groups = call<[string, string[]][]>("conversationRunningTurns", {
    r: [
      { thread_id: "a", turn_id: "t1" },
      { thread_id: "b", turn_id: "t2" },
      { thread_id: "a", turn_id: "t3" },
    ],
  });
  assert.deepEqual(groups, [
    ["a", ["t1", "t3"]],
    ["b", ["t2"]],
  ]);
  assert.equal(call<[string, string[]][] | null>("conversationRunningTurns", { r: [{ thread_id: "a" }] }), null);
});

check("conversation-rows-before", () => {
  assert.deepEqual(call("conversationRowsBefore", { f: true, c: 3, o: "2026-01-01" }), {
    count: 3,
    oldestAt: "2026-01-01",
  });
  assert.deepEqual(call("conversationRowsBefore", { f: false, c: 9, o: "2026-01-01" }), {
    count: 0,
    oldestAt: null,
  });
});

check("conversation-page-cursor", () => {
  const v2 = {
    version: 2,
    groupStart: "g",
    groupFirst: 1,
    groupId: "id",
    turnRank: 0,
    createdAt: "2026",
    ordinal: 2,
    messageId: "m",
  };
  assert.deepEqual(call("conversationPageCursor", { c: v2, r: null }), v2);
  const v1 = { version: 1, createdAt: "2026", ordinal: 2, messageId: "m1" };
  assert.deepEqual(call("conversationPageCursor", { c: v1, r: null }), {
    version: 2,
    createdAt: "2026",
    ordinal: 2,
    messageId: "m1",
    groupStart: "2026",
    groupFirst: 2,
    groupId: "message:m1",
    turnRank: 0,
  });
  assert.deepEqual(
    call("conversationPageCursor", {
      c: v1,
      r: { group_start: "gs", group_first: 5, group_id: "turn:g", turn_rank: 1 },
    }),
    {
      version: 2,
      createdAt: "2026",
      ordinal: 2,
      messageId: "m1",
      groupStart: "gs",
      groupFirst: 5,
      groupId: "turn:g",
      turnRank: 1,
    },
  );
  assert.deepEqual(call("conversationPageCursor", { c: v1, r: { group_first: 5, group_id: "g", turn_rank: 1 } }), {
    e: "Invalid SQLite column group_start.",
  });
});

check("conversation-reply-ids", () => {
  assert.deepEqual(
    call<string[]>("conversationReplyIds", {
      m: [
        { id: "m1", replyToMessageId: "m2" },
        { id: "m2", replyToMessageId: "m1" },
        { id: "m3", replyToMessageId: "m4" },
        { id: "m4", replyToMessageId: null },
        { id: "m5", replyToMessageId: "x" },
        { id: "m6", replyToMessageId: "x" },
      ],
    }),
    ["x"],
  );
});

check("conversation-page-result", () => {
  const firstRow = {
    group_start: "gs",
    group_first: 2,
    group_id: "g1",
    turn_rank: 1,
    created_at: "2026-01-01T00:00:00Z",
    ordinal: 4,
    message_id: "m1",
  };
  const page = call<{
    agentId: string;
    threadId: string | null;
    activeTurnId: string | null;
    revision: number;
    messages: DynamicRecord[];
    references: DynamicRecord;
    pageInfo: DynamicRecord;
  }>("conversationPageResult", {
    a: "agent-1",
    t: "thread-1",
    h: { active_turn_id: "turn-1", last_event_sequence: 7 },
    m: [{ id: "m1" }],
    r: { r1: { id: "r1" } },
    f: firstRow,
    o: { count: 2, oldestAt: "2025-12-31T00:00:00Z" },
  });
  const cursor = {
    version: 2,
    groupStart: "gs",
    groupFirst: 2,
    groupId: "g1",
    turnRank: 1,
    createdAt: "2026-01-01T00:00:00Z",
    ordinal: 4,
    messageId: "m1",
  };
  assert.deepEqual(page, {
    agentId: "agent-1",
    threadId: "thread-1",
    activeTurnId: "turn-1",
    revision: 7,
    messages: [{ id: "m1" }],
    references: { r1: { id: "r1" } },
    pageInfo: {
      hasOlder: true,
      olderCursor: Buffer.from(JSON.stringify(cursor), "utf8").toString("base64url"),
      olderCount: 2,
      oldestAt: "2025-12-31T00:00:00Z",
    },
  });
  assert.deepEqual(
    call("conversationPageResult", {
      a: "agent-1",
      t: null,
      h: null,
      m: [],
      r: {},
      f: null,
      o: { count: 0, oldestAt: null },
    }),
    {
      agentId: "agent-1",
      threadId: null,
      activeTurnId: null,
      revision: 0,
      messages: [],
      references: {},
      pageInfo: { hasOlder: false, olderCursor: null },
    },
  );
});

check("crm-plan-search-strings", () => {
  const strings = call<string[]>("crmPlanSearchStrings", {
    a: [
      { kind: "mutation", args: [{ $searchText: { name: "Café", notes: "Pays tôt", extra: "ignored" } }] },
      { kind: "record", details: { x: { $searchText: { name: "Ada", contactName: "Élodie" } } } },
    ],
    v: { numbers: [1, 2], other: "Solo" },
    r: { $searchText: { notes: "Résumé" } },
  });
  assert.deepEqual(strings, ["Café", "Pays tôt", "Ada", "Élodie", "Résumé"]);
});

check("crm-resolve-plan-value", () => {
  const normalized = { Café: "cafe", "Pays tôt": "pays tot", Ada: "ada", Élodie: "elodie" };
  const resolved = call<DynamicRecord[]>("crmResolvePlanValue", {
    v: [
      { $var: "id" },
      { $var: "missing" },
      { $join: { list: "numbers", separator: " / " } },
      { $join: { list: "nope", separator: ", " } },
      { $searchText: { name: "Café", contactName: "Élodie", notes: "Pays tôt", extra: "ignored" } },
      { plain: { $var: "numbers" } },
    ],
    s: { numbers: [1, 2], id: "cust-1" },
    t: normalized,
  });
  assert.equal(resolved[0], "cust-1");
  assert.equal(resolved[1], null);
  assert.equal(resolved[2], "1 / 2");
  assert.equal(resolved[3], "");
  assert.equal(
    resolved[4],
    JSON.stringify({
      name: "cafe",
      contactName: "elodie",
      contactEmail: "",
      phone: "",
      billingEmail: "",
      domain: "",
      taxId: "",
      address: "",
      stripeCustomerId: "",
      notes: "pays tot",
    }),
  );
  assert.deepEqual(resolved[5], { plain: [1, 2] });
});

check("agent-task-flags", () => {
  assert.deepEqual(
    call("agentTaskFlags", {
      task: { closedAt: null, agentId: "a1", origin: "user", routineId: null, branch: null },
      agentId: "a1",
    }),
    { o: true, m: true, s: true, p: true, a: false, g: false, b: false, r: false },
  );
  assert.deepEqual(call("agentTaskFlags", { task: null, agentId: null }), {
    o: false,
    m: false,
    s: false,
    p: false,
    a: false,
    g: false,
    b: false,
    r: false,
  });
});

check("agent-branch-source", () => {
  assert.deepEqual(
    call("agentBranchSource", {
      agentId: "a",
      taskId: null,
      mainThreadId: "main",
      snapshot: null,
      task: null,
      executionActive: false,
      laneActive: false,
    }),
    { o: true, i: "main", t: null, r: false },
  );
  assert.deepEqual(
    call("agentBranchSource", {
      agentId: "a",
      taskId: null,
      mainThreadId: null,
      snapshot: null,
      task: null,
      executionActive: false,
      laneActive: false,
    }),
    { o: false },
  );
});

check("agent-routine-thread", () => {
  assert.deepEqual(
    call("agentRoutineThread", {
      existing: null,
      text: "My Task",
      titleLimit: 80,
      openLimit: 8,
      openCount: 0,
    }),
    { a: "create", o: false, r: false, t: "My Task" },
  );
});

check("agent-admission", () => {
  assert.deepEqual(
    call("agentAdmission", {
      open: [],
      finished: [],
      held: [],
      userWritten: [],
      limit: 8,
      unfinishedLimit: 8,
      openCount: 0,
      starting: true,
      running: false,
      reopening: false,
    }),
    { a: "start", r: [] },
  );
});

check("agent-dispatch-enqueue", () => {
  assert.deepEqual(
    call("agentDispatchEnqueue", {
      agentId: "a",
      requesterIds: ["r"],
      starting: true,
      taskId: "t",
      heldRequestIds: ["h"],
      text: "hello",
      key: "k",
    }),
    {
      sender: { kind: "agent", agentId: "a" },
      recipientAgentIds: ["a"],
      text: "hello",
      replyToMessageId: null,
      idempotencyKey: "k",
      requesterIds: ["r"],
      taskId: "t",
      heldRequestIds: ["h"],
    },
  );
});

check("agent-branch-files", () => {
  const attachment = {
    id: "f1",
    name: "a.txt",
    size: 1,
    kind: "file",
    mimeType: "text/plain",
    previewKind: "text",
    previewUrl: null,
  };
  assert.deepEqual(call("agentBranchFiles", { messages: [{ attachments: [attachment] }] }), [attachment]);
});

check("agent-public-hold", () => {
  assert.equal(call<string | null>("agentPublicHold", { reason: "machine" }), "server-busy");
  assert.equal(call<string | null>("agentPublicHold", { reason: null }), null);
});

check("boot-stateless-planning", () => {
  const threads = call<{ a: DynamicRecord[]; e: DynamicRecord[] }>("bootThreadsPlan", {
    a: [{ id: "a1", threadId: "old", name: "A" }],
    e: [{ id: "a1", threadId: "new", channelId: "ch" }],
    t: [],
  });
  assert.deepEqual(threads.a, [{ a: "c", i: "a1", t: "new", c: "ch" }]);
  assert.equal(Array.isArray(threads.e), true);
  assert.deepEqual(call("bootRecoveredOutcome", { recovered: null, deliveryTurnId: null }), {
    t: "interrupted",
    r: "OpenBot restarted before this delivery reached a confirmed terminal state.",
    m: null,
  });
  assert.deepEqual(
    call("bootTargetPick", {
      agents: [{ id: "a1", threadId: "old", name: "A" }],
      agentId: "a1",
      hookThreadId: null,
    }),
    { i: 0, t: "old" },
  );
  assert.deepEqual(call("bootTargetPick", { agents: [], agentId: "none", hookThreadId: null }), {
    i: null,
    t: null,
  });
  assert.deepEqual(call("bootReconcilePrepare", { unresolved: [], lanes: [], ownChatAgentId: null }), { e: [], c: [] });
  assert.deepEqual(
    call("bootReconcileTerminal", {
      recovered: { terminal: "completed", reason: null },
      cut: false,
      hasContinuation: false,
      stopped: false,
    }),
    { t: "completed", k: "recovered", r: null },
  );
  assert.deepEqual(
    call("bootRequeuePlan", {
      deliveryIds: ["d1"],
      continuation: true,
      turnId: "t1",
      terminal: "completed",
      target: true,
      retries: [],
    }),
    [{ i: "d1", k: "plan", r: false }],
  );
  assert.deepEqual(call("bootSearchWait", { failed: true, ready: false, retryMs: 1000, elapsedMs: 0 }), {
    n: 2000,
    w: 1000,
    d: false,
  });
  assert.deepEqual(call("bootReconcileMessages", { streaming: [], terminal: "failed", continuation: null }), {
    m: [],
    c: 0,
    l: null,
  });
  assert.deepEqual(
    call("bootMergeMessages", {
      messages: [{ id: "m1", text: "old" }],
      changed: [{ id: "m1", text: "new" }],
      append: null,
    }),
    [{ id: "m1", text: "new" }],
  );
});

check("messaging-stateless-validators", () => {
  assert.deepEqual(call("messagingDeliverResult", { a: { posted: true } }), { posted: true });
  assert.deepEqual(call("messagingDeliverResult", { a: { error: "no", failure: "gone" } }), { failure: "gone" });
  assert.deepEqual(
    call("messagingDestinationOptions", {
      r: [{ connectionId: "c1", platform: "slack", workspaceName: "Team" }],
      a: [{ places: [{ id: "p1", name: "General" }] }],
    }),
    [
      {
        connectionId: "c1",
        platform: "slack",
        connectionName: "Team",
        places: [{ id: "p1", name: "General" }],
        placesFailed: false,
      },
    ],
  );
  assert.deepEqual(
    call("messagingTeammateRequests", {
      r: [
        { agentId: "a", started: false, behindOtherWork: false },
        { agentId: "b", started: true, behindOtherWork: true },
      ],
      b: [true, true],
    }),
    [
      { agentId: "a", behindOtherWork: true },
      { agentId: "b", behindOtherWork: false },
    ],
  );
  assert.deepEqual(call("messagingUndeliveredMessage", { i: "id", c: "2026", t: "hello" }), {
    id: "id",
    author: "system",
    source: "system",
    status: "completed",
    createdAt: "2026",
    itemType: "no-answer-notice",
    text: "hello",
  });
  assert.deepEqual(
    call("messagingPingPlan", {
      v: {
        connectionId: "c",
        platformChannelId: "ch",
        threadKey: "ts",
        userIds: ["u"],
        agentId: "a",
        text: " Hello ",
      },
      s: false,
      l: 5,
    }),
    {
      connectionId: "c",
      platformChannelId: "ch",
      threadKey: "ts",
      userIds: ["u"],
      agentId: "a",
      text: " Hell",
    },
  );
  assert.deepEqual(
    call("messagingOutboundPlan", {
      c: { tool: "messaging_post", place: "p" },
      r: { connectionId: "c" },
      a: "a1",
      w: { error: "Nope" },
    }),
    { e: "Nope", p: null, r: { error: "Nope" } },
  );
  const created = flow<{ instance: number }>("create");
  try {
    assert.deepEqual(call("messagingStopPlan", { i: created.instance, l: { linkId: "l1" }, a: "u", c: [] }), {
      a: [],
      s: false,
    });
  } finally {
    flow("drop", { i: created.instance });
  }
});

const failed = results.filter((entry) => !entry.pass);
const report = { ok: failed.length === 0, total: results.length, failed: failed.length, results };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) process.exit(1);
