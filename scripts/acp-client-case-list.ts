import { spawnSync } from "node:child_process";
import { join, resolve } from "node:path";
import type { McpServerConfig } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import {
  CLINE_ACP_FLAVOR,
  COPILOT_ACP_FLAVOR,
  CURSOR_ACP_FLAVOR,
  customAgentFlavor,
  DEVIN_ACP_FLAVOR,
  GROK_ACP_FLAVOR,
  HERMES_ACP_FLAVOR,
  KIMI_ACP_FLAVOR,
  KIMI_CLI_ACP_FLAVOR,
  MISTRAL_ACP_FLAVOR,
} from "../src/backend/acp-flavor";
import { ANTIGRAVITY_ACP_FLAVOR } from "../src/backend/acp-flavor-antigravity";
import { OPENCODE_ACP_FLAVOR } from "../src/backend/acp-flavor-opencode";
import type { AcpProviderOptions } from "../src/backend/acp-shared";
import type { AppServerRequest } from "../src/backend/protocol";
import { providerCall, providerFailure } from "../src/backend/provider-client-effects";
import type { ProviderHistoryFragment } from "../src/backend/provider-history";
import type { AcpCase, AcpCaseRun } from "./acp-client-cases";

const CONFIG = [
  {
    id: "model",
    type: "select",
    category: "model",
    name: "Model",
    currentValue: "case/one",
    options: [
      { value: "case/one", name: "One" },
      { value: "case/two", name: "Two – ñ 🙂" },
    ],
  },
  {
    id: "effort",
    type: "select",
    category: "thought_level",
    name: "Effort",
    currentValue: "medium",
    options: [
      { value: "low", name: "Low" },
      { value: "medium", name: "Medium" },
      { value: "high", name: "High" },
    ],
  },
];
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const MCP_SERVER = resolve(import.meta.dirname, "fixtures/acp-case-mcp-server.mjs");

const say = (text: string, messageId = "m1") => ({
  update: { sessionUpdate: "agent_message_chunk", messageId, content: { type: "text", text } },
});
const think = (text: string) => ({
  update: { sessionUpdate: "agent_thought_chunk", content: { type: "text", text } },
});
const tool = (toolCallId: string, fields: DynamicRecord = {}) => ({
  update: {
    sessionUpdate: "tool_call",
    toolCallId,
    title: "Run ls",
    kind: "execute",
    status: "pending",
    rawInput: { command: "ls" },
    ...fields,
  },
});
const toolUpdate = (toolCallId: string, fields: DynamicRecord) => ({
  update: { sessionUpdate: "tool_call_update", toolCallId, ...fields },
});
const end = { end: "end_turn" };
const OPTIONS = [
  { optionId: "once", name: "Allow", kind: "allow_once" },
  { optionId: "always", name: "Always", kind: "allow_always" },
  { optionId: "no", name: "Reject", kind: "reject_once" },
];
const permission = (toolCallId: string, fields: DynamicRecord = {}, more: DynamicRecord = {}) => ({
  request: "session/request_permission",
  params: {
    toolCall: {
      toolCallId,
      title: "Run pwd",
      kind: "execute",
      status: "pending",
      rawInput: { command: "pwd" },
      ...fields,
    },
    options: OPTIONS,
  },
  ...more,
});
const accept = () => ({ decision: "accept" });
const decline = () => ({ decision: "decline" });

interface NestedValue {
  readonly a: string | NestedValue;
}
const nested = (depth: number): string | NestedValue => (depth === 0 ? "x" : { a: nested(depth - 1) });
const begin = (run: AcpCaseRun, threadId: string, clientTurnId: string, text: string) =>
  run.call("turn/start", { threadId, clientTurnId, input: [{ type: "text", text }] });
const HELD = { header: "zebra-lamp-4417-qq", url: "team=quiet-otter-9921-ww", env: "copper-finch-5530-ee" };
const HELD_TEXT = Object.values(HELD).join(" and ");

const PROMPTS = {
  "say-plain": [say("Hola "), say("señor 🙂"), end],
  "say-thinking": [think("Pienso"), think(" más"), say("Listo.\n\n"), say("Fin.", "m2"), end],
  "say-tagged": [say("<think>Plan ñ</think>"), say("Answer."), end],
  "say-tagged-split": [say("<thi"), say("nk>Plan"), say(" more</th"), say("ink>\n\nDone."), end],
  "use-tool": [
    say("Before."),
    tool("t1"),
    toolUpdate("t1", { status: "in_progress" }),
    toolUpdate("t1", {
      status: "completed",
      content: [{ type: "content", content: { type: "text", text: "file.txt" } }],
      rawOutput: { exitCode: 0, output: "file.txt" },
    }),
    say("After.", "m2"),
    end,
  ],
  "edit-file": [
    tool("e1", {
      title: "Edit a.txt",
      kind: "edit",
      rawInput: { path: "a.txt" },
      locations: [{ path: "/work/a.txt", line: 3 }],
      content: [{ type: "diff", path: "/work/a.txt", oldText: "old\n", newText: "new\n" }],
    }),
    toolUpdate("e1", { status: "completed" }),
    end,
  ],
  "tool-fails": [
    tool("f1"),
    toolUpdate("f1", {
      status: "failed",
      content: [{ type: "content", content: { type: "text", text: "no such file" } }],
    }),
    say("It failed."),
    end,
  ],
  "make-plan": [
    {
      update: {
        sessionUpdate: "plan",
        entries: [
          { content: "First", priority: "high", status: "in_progress" },
          { content: "Second", priority: "low", status: "pending" },
        ],
      },
    },
    say("Planned."),
    end,
  ],
  "show-usage": [
    { update: { sessionUpdate: "usage_update", used: 1200, size: 200_000, cost: { amount: 0.25, currency: "USD" } } },
    say("Counted."),
    {
      end: "end_turn",
      result: { usage: { inputTokens: 10, outputTokens: 5, totalTokens: 15, cachedReadTokens: 2, thoughtTokens: 1 } },
    },
  ],
  "send-picture": [
    {
      update: {
        sessionUpdate: "agent_message_chunk",
        messageId: "m1",
        content: { type: "image", data: PNG, mimeType: "image/png" },
      },
    },
    end,
  ],
  "answer-nothing": [end],
  "stop-tokens": [say("Half"), { end: "max_tokens" }],
  "stop-refusal": [say("No."), { end: "refusal" }],
  "stop-requests": [say("Many"), { end: "max_turn_requests" }],
  "agent-error": [say("Partial"), { error: { code: -32603, message: "Internal error", data: { message: "boom ñ" } } }],
  "agent-auth": [{ error: { code: -32000, message: "Authentication required" } }],
  "agent-limit": [{ error: { code: -32603, message: "429 Too Many Requests: rate limit reached" } }],
  "raw-noise": [{ raw: "not json at all" }, { raw: "" }, say("Still here."), end],
  "stderr-secret": [{ stderr: "using key sk-case-ñandú-secret now" }, { wait: 40 }, say("Ok."), end],
  "other-session": [{ sessionId: "stranger", ...say("Not for you.") }, say("For you."), end],
  commands: [
    { update: { sessionUpdate: "available_commands_update", availableCommands: [{ name: "init", description: "x" }] } },
    { update: { sessionUpdate: "current_mode_update", currentModeId: "plan" } },
    { update: { sessionUpdate: "config_option_update", configOptions: CONFIG } },
    { update: { sessionUpdate: "something_new", value: 1 } },
    say("Ok."),
    end,
  ],
};

async function everyPrompt(run: AcpCaseRun): Promise<void> {
  await run.call("initialize");
  await run.call("model/list");
  await run.call("account/read");
  const id = await run.open();
  for (const name of Object.keys(PROMPTS)) await run.turn(id, name);
}

const flavors: Readonly<Record<string, readonly [AcpProviderOptions["provider"], AcpProviderOptions["flavor"]]>> = {
  plain: ["opencode", {}],
  opencode: ["opencode", OPENCODE_ACP_FLAVOR],
  cline: ["cline", CLINE_ACP_FLAVOR],
  copilot: ["copilot", COPILOT_ACP_FLAVOR],
  grok: ["grok", GROK_ACP_FLAVOR],
  hermes: ["hermes", HERMES_ACP_FLAVOR],
  cursor: ["cursor", CURSOR_ACP_FLAVOR],
  kimi: ["kimi", KIMI_ACP_FLAVOR],
  kimiCli: ["kimi", KIMI_CLI_ACP_FLAVOR],
  devin: ["devin", DEVIN_ACP_FLAVOR],
  mistral: ["mistral", MISTRAL_ACP_FLAVOR],
  antigravity: ["antigravity", ANTIGRAVITY_ACP_FLAVOR],
  customKimi: ["kimi", customAgentFlavor("kimi")],
  customGemini: ["opencode", customAgentFlavor("gemini")],
  customOpenCode: ["opencode", customAgentFlavor("opencode")],
};

const flavorCases = Object.entries(flavors).map(
  ([name, [provider, flavor]]): AcpCase => ({
    name: `prompts-${name}`,
    plan: { config: CONFIG, prompts: PROMPTS },
    options: () => ({
      provider,
      flavor,
      redactValues: () => ["case-ñandú-secret"],
      turnStallMs: 4_000,
      firstUpdateMs: 1_500,
    }),
    run: everyPrompt,
  }),
);

const stored = (fragments: Array<ProviderHistoryFragment & { threadId: string }>): AcpProviderOptions["history"] => ({
  append: (threadId, fragment) =>
    Effect.sync(() => {
      fragments.push({ ...fragment, threadId });
    }),
  complete: () => Effect.succeed(fragments.length > 0),
  read: ({ threadId }, consume) =>
    Effect.gen(function* () {
      for (const fragment of fragments)
        if (fragment.threadId === threadId && !(yield* consume({ ...fragment, complete: true }))) return;
    }),
});

const state = (run: AcpCaseRun, threadId: string) =>
  run.note("state", {
    releasable: run.client.canReleaseProcess?.(),
    background: run.client.runsBackgroundWork?.(),
    window: run.client.contextWindow?.(threadId),
    local: run.client.servesLocalModel?.(threadId),
    image: run.client.imageInput?.(threadId),
    provisional: run.client.provisionalAnswers,
    compaction: run.client.contextCompaction,
    marker: run.client.quietAnswerMarker?.(threadId),
    fixed: run.client.mcpToolsFixedAtStart?.(threadId),
    catalog: run.client.catalogAsMcpTools?.("m"),
  });

async function openThread(run: AcpCaseRun, params?: DynamicRecord): Promise<string> {
  await run.call("initialize");
  return run.open(params);
}

const mcpServer = (name: string, fields: Partial<McpServerConfig>): McpServerConfig => ({
  id: name.toLowerCase(),
  name,
  transport: "http",
  enabled: true,
  command: "",
  args: [],
  env: [],
  envPassthrough: [],
  workingDirectory: "",
  url: "",
  headers: [],
  ...fields,
});
const mcpHttp = (name: string) =>
  mcpServer(name, { url: "https://mcp.example.com/mcp", headers: [{ key: "x-key", value: "v" }] });
const mcpStdio = (name: string) =>
  mcpServer(name, { transport: "stdio", command: "node", args: [MCP_SERVER], env: [{ key: "A", value: "1" }] });

const NAMESPACES = [
  {
    type: "namespace",
    name: "openbot",
    tools: [
      { type: "function", name: "greet", description: "Greets.", inputSchema: { type: "object", properties: {} } },
    ],
  },
];

const notedDrops: unknown[] = [];
const dropsInto = (drops: unknown[]): Partial<AcpProviderOptions> => {
  drops.splice(0);
  return {
    reportMcpDrops: (provider, reported) => {
      drops.push([provider, ...reported]);
    },
  };
};
const compactionStatus = (status: unknown) => (status === "running" || status === "completed" ? status : "failed");

const cases: readonly AcpCase[] = [
  {
    name: "start-options",
    plan: { config: CONFIG, authMethods: [{ id: "key", name: "Key" }], prompts: PROMPTS },
    options: () => ({
      authenticate: (agent) => providerCall(() => agent.authenticate({ methodId: "key" })).pipe(Effect.asVoid),
      readAccount: (agent) =>
        providerCall(() => agent.extMethod("case/account", {})).pipe(
          Effect.as({ email: "case@example.com", planType: "pro" }),
          Effect.catch(() => Effect.succeed({ email: null })),
        ),
      additionalModels: () =>
        Effect.succeed([
          {
            id: "extra/model",
            name: "Extra",
            description: "Added.",
            defaultReasoningEffort: "low",
            supportedReasoningEfforts: ["low", "high"],
            reasoningEffortConfigurable: false,
            reasoningEffortWireValues: new Map(),
            usesModelReasoningEffort: null,
          },
        ]),
      modelName: (id, name) => `${name} (${id})`,
      encodesModelIds: "whole",
      readRateLimits: (_agent, model) =>
        Effect.succeed({
          rateLimits: {
            limitId: String(model),
            primary: { usedPercent: 12, windowDurationMins: 60, resetsAt: 1 },
            secondary: null,
          },
          rateLimitsByLimitId: null,
        }),
      customEndpoint: (model) =>
        model === "case/one"
          ? { name: "Local ñ", host: "localhost", hasCredentials: false, contextWindow: 4096 }
          : null,
      localModel: (model) => model === "case/one",
      carriedSessionId: (id) => Effect.succeed(`carried-${id}`),
    }),
    run: async (run) => {
      await run.call("initialize");
      const listed = await run.call("model/list");
      await run.call("account/read");
      const models = Array.isArray(listed?.data) ? listed.data.filter(isDynamicRecord) : [];
      const model = String(
        models.find((entry) => String(entry.displayName ?? entry.name).includes("One"))?.id ?? "case/one",
      );
      const id = await run.open({ model });
      await run.call("account/rateLimits/read", { model });
      await run.turn(id, "say-plain", { model, effort: "high" });
      state(run, id);
      await run.effect("carried", () => run.client.carriedSessionId?.(id));
      await run.effect("settings", () => run.client.readSessionSettings?.(id));
      await run.effect("set", () => run.client.setSessionSetting?.(id, "effort", "low"));
      await run.effect("set wrong", () => run.client.setSessionSetting?.(id, "effort", "huge"));
      await run.effect("set missing", () => run.client.setSessionSetting?.(id, "nothing", true));
      await run.effect("settings unknown", () => run.client.readSessionSettings?.("nobody"));
    },
  },
  {
    name: "unknown-requests",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      const id = await openThread(run);
      for (const [method, params] of [
        ["nothing/here", {}],
        ["thread/start", {}],
        ["thread/resume", { cwd: run.folder }],
        ["thread/resume", { threadId: "", cwd: run.folder }],
        ["thread/read", {}],
        ["thread/read", { threadId: "nobody" }],
        ["turn/start", {}],
        ["turn/start", { threadId: "nobody", input: [] }],
        ["turn/steer", { threadId: id }],
        ["turn/interrupt", { threadId: id }],
        ["turn/interrupt", { threadId: id, turnId: "old" }],
        ["turn/interrupt", { threadId: "nobody" }],
        ["thread/compact/start", { threadId: id }],
        ["plugin/list", {}],
        ["model/list", { includeHidden: true }],
      ] satisfies Array<[string, DynamicRecord]>)
        await run.call(method, params);
      await run.agentGot("session/close", 2);
      await run.turn(id, "", { input: [] });
    },
  },
  {
    name: "process-dies-in-turn",
    plan: {
      config: CONFIG,
      prompts: {
        die: [say("Starting"), { stderr: "Error: out of memory sk-case-ñandú-secret" }, { wait: 40 }, { exit: 7 }],
        ...PROMPTS,
      },
    },
    options: () => ({ redactValues: () => ["case-ñandú-secret"], causeLine: (line) => line.includes("out of memory") }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "die");
      await run.until("exit", () => run.events.some((event) => event[0] === "exit"));
      run.note("running after exit", run.client.running);
      await run.call("model/list");
      run.client.start();
      await run.call("initialize");
      await run.call("thread/resume", { threadId: id, cwd: run.folder, model: "default", dynamicTools: [] });
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "missing-program",
    plan: {},
    executable: "/nonexistent/case-agent",
    run: async (run) => {
      await run.call("initialize");
      await run.until("exit", () => run.events.some((event) => event[0] === "exit"));
    },
  },
  {
    name: "start-fails",
    plan: { startError: "Error: cannot open the database" },
    run: async (run) => {
      await run.call("initialize");
      await run.until("exit", () => run.events.some((event) => event[0] === "exit"));
    },
  },
  {
    name: "start-times-out",
    plan: { replies: { initialize: { silent: true } } },
    timeoutMs: 1_200,
    run: async (run) => {
      await run.call("initialize");
      await run.call("initialize");
    },
  },
  {
    name: "initialize-refused",
    plan: { replies: { initialize: { error: { code: -32600, message: "Too old client" } } } },
    run: async (run) => {
      await run.call("initialize");
      await run.call("account/read");
    },
  },
  {
    name: "signed-out",
    plan: {
      config: CONFIG,
      replies: { "session/new": { error: { code: -32000, message: "Authentication required" } } },
    },
    options: () => ({ flavor: { authRequiredSignsOut: true } }),
    run: async (run) => {
      await run.call("initialize");
      await run.call("account/read");
      await run.call("model/list");
      await run.open();
    },
  },
  {
    name: "signed-out-plain",
    plan: {
      config: CONFIG,
      replies: { "session/new": { error: { code: -32000, message: "Authentication required" } } },
    },
    run: async (run) => {
      await run.call("initialize");
      await run.call("account/read");
      await run.open();
    },
  },
  {
    name: "no-models",
    plan: { config: [] },
    run: async (run) => {
      await run.call("initialize");
      await run.call("model/list");
      await run.agentGot("session/close");
    },
  },
  {
    name: "no-models-allowed",
    plan: { config: [], prompts: PROMPTS },
    options: () => ({ allowNoModels: true }),
    run: async (run) => {
      await run.call("initialize");
      await run.call("model/list");
      await run.turn(await run.open(), "say-plain");
    },
  },
  {
    name: "no-models-signed-out",
    plan: { config: [] },
    options: () => ({ noModelsWhenSignedOut: true }),
    run: async (run) => {
      await run.call("initialize");
      await run.call("account/read");
      await run.open();
      await run.agentGot("session/close");
    },
  },
  {
    name: "saved-key-messages",
    plan: { config: CONFIG, prompts: PROMPTS },
    options: () => ({
      savedKeyLimitMessage: (detail) => (detail.includes("429") ? "Your saved key reached its limit." : null),
      savedKeyRefusedMessage: () => "Your saved key was refused.",
      authBlockedMessage: () => null,
      savedKey: () => true,
      providerKeyStored: () => true,
      providerRefusalStatus: () => 401,
      savedKeyShadowed: () => false,
    }),
    run: async (run) => {
      const id = await openThread(run);
      for (const name of ["agent-limit", "agent-auth", "agent-error", "say-plain"]) await run.turn(id, name);
    },
  },
  {
    name: "permissions-accept",
    plan: {
      config: CONFIG,
      prompts: {
        ask: [
          tool("p1"),
          permission("p1"),
          permission("p2", {
            kind: "edit",
            title: "Write a.txt",
            rawInput: { path: "a.txt" },
            locations: [{ path: "/work/a.txt" }],
          }),
          permission("p3", { kind: "fetch", title: "Open page", rawInput: { url: "https://example.com" } }),
          permission("p4", { kind: "other", title: "Something", rawInput: { value: "ñ 🙂 \\" } }),
          say("Done."),
          end,
        ],
      },
    },
    answers: {
      "item/commandExecution/requestApproval": accept,
      "item/fileChange/requestApproval": accept,
      "item/permissions/requestApproval": ({ params }: AppServerRequest) => ({
        permissions: isDynamicRecord(params) ? params.permissions : {},
        scope: "turn",
      }),
    },
    run: async (run) => run.turn(await openThread(run), "ask"),
  },
  {
    name: "permissions-decline",
    plan: {
      config: CONFIG,
      prompts: {
        ask: [
          tool("p1"),
          permission("p1"),
          permission("p2", { kind: "edit" }),
          permission("p3", { kind: "other" }),
          say("Ok."),
          end,
        ],
      },
    },
    answers: {
      "item/commandExecution/requestApproval": decline,
      "item/fileChange/requestApproval": () => new Error("The user left."),
      "item/permissions/requestApproval": () => ({ permissions: {}, scope: "turn" }),
    },
    run: async (run) => run.turn(await openThread(run), "ask"),
  },
  {
    name: "permission-withdrawn",
    plan: {
      config: CONFIG,
      prompts: { ask: [tool("p1"), permission("p1", {}, { cancelAfter: 80 }), say("Went on."), end] },
    },
    run: async (run) => run.turn(await openThread(run), "ask"),
  },
  {
    name: "permission-interrupt",
    plan: {
      config: CONFIG,
      prompts: {
        ask: [tool("p1"), permission("p1", {}, { free: true }), { until: "session/cancel" }, { end: "cancelled" }],
        ...PROMPTS,
      },
    },
    run: async (run) => {
      const id = await openThread(run);
      const turn = run.turn(id, "ask");
      await run.until("approval", () => run.events.some((event) => event[0] === "request"));
      run.note("runs", run.client.runsTurn?.(id, "turn-1"));
      await run.call("turn/interrupt", { threadId: id, turnId: "turn-1" });
      await turn;
      run.note("runs", run.client.runsTurn?.(id, "turn-1"));
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "elicitation",
    plan: {
      config: CONFIG,
      prompts: {
        form: [
          {
            request: "elicitation/create",
            params: {
              mode: "form",
              message: "Which size? ñ",
              requestedSchema: {
                type: "object",
                properties: {
                  size: { type: "string", title: "Size", enum: ["S", "L"] },
                  count: { type: "integer", title: "Count" },
                  gift: { type: "boolean", title: "Gift" },
                },
                required: ["size"],
              },
            },
          },
          say("Thanks."),
          end,
        ],
        link: [
          {
            request: "elicitation/create",
            params: { mode: "url", message: "Sign in", url: "https://example.com/x", elicitationId: "e" },
          },
          say("Ok."),
          end,
        ],
        strange: [
          { request: "case/unknown", params: { a: 1 } },
          { notify: "case/notice", params: { b: 2 } },
          say("Ok."),
          end,
        ],
      },
    },
    answers: {
      "item/tool/requestUserInput": () => ({
        answers: { size: { answers: ["L"] }, count: { answers: ["3"] }, gift: { answers: ["Yes"] } },
      }),
    },
    run: async (run) => {
      const id = await openThread(run);
      for (const name of ["form", "link", "strange"]) await run.turn(id, name);
    },
  },
  {
    name: "interrupt-plain",
    plan: {
      config: CONFIG,
      prompts: { long: [say("Working"), { until: "session/cancel" }, say(" more"), { end: "cancelled" }], ...PROMPTS },
    },
    run: async (run) => {
      const id = await openThread(run);
      const turn = run.turn(id, "long");
      await run.agentGot("session/prompt");
      await run.pause(60);
      await run.call("turn/interrupt", { threadId: id });
      await turn;
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "interrupt-then-resume",
    plan: { config: CONFIG, prompts: { long: [say("Working"), { wait: 60_000 }], ...PROMPTS } },
    options: () => ({ flavor: { cancelLocallyThenResume: true } }),
    run: async (run) => {
      const id = await openThread(run);
      const turn = run.turn(id, "long");
      await run.agentGot("session/prompt");
      await run.pause(60);
      await run.call("turn/interrupt", { threadId: id });
      await turn;
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "stall",
    plan: {
      config: CONFIG,
      prompts: { quiet: [say("Hm"), { until: "session/cancel" }, { end: "cancelled" }], ...PROMPTS },
    },
    options: () => ({ turnStallMs: 600 }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "quiet");
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "first-update-late",
    plan: { config: CONFIG, prompts: { quiet: [{ until: "session/cancel" }, { end: "cancelled" }], ...PROMPTS } },
    options: () => ({ firstUpdateMs: 400, turnStallMs: 1_500 }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "quiet");
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "shutdown-in-turn",
    plan: { config: CONFIG, prompts: { long: [say("Working"), { wait: 60_000 }] } },
    run: async (run) => {
      const id = await openThread(run);
      await run.call("turn/start", { threadId: id, clientTurnId: "turn-1", input: [{ type: "text", text: "long" }] });
      await run.agentGot("session/prompt");
      await run.pause(60);
      run.client.markTurnsStoppedForShutdown?.();
    },
  },
  {
    name: "release-and-reopen",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      const first = await openThread(run);
      await run.turn(first, "say-plain");
      const second = await run.open();
      state(run, first);
      await run.effect("release", () => run.client.releaseThread?.(first));
      await run.effect("release unknown", () => run.client.releaseThread?.("nobody"));
      await run.turn(first, "say-plain");
      await run.effect("release idle", () => run.client.releaseIdleThreads?.());
      state(run, second);
      await run.call("thread/read", { threadId: second });
      await run.turn(second, "use-tool");
      await run.effect("release quiet", () => run.client.releaseQuietBackgroundThreads?.());
      await run.effect("wakes", () => run.client.wakesAfterBackgroundWork?.(second));
    },
  },
  {
    name: "release-cannot-reopen",
    plan: { config: CONFIG, capabilities: { sessionCapabilities: {} }, prompts: PROMPTS },
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "say-plain");
      state(run, id);
      await run.effect("release", () => run.client.releaseThread?.(id));
      await run.turn(id, "say-plain");
      await run.call("thread/resume", { threadId: "older", cwd: run.folder, model: "default", dynamicTools: [] });
    },
  },
  {
    name: "resume-loads",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true },
      prompts: PROMPTS,
      replies: {
        "session/load": [{ steps: [say("Old answer"), think("Old thought")], result: { configOptions: CONFIG } }],
      },
    },
    run: async (run) => {
      await run.call("initialize");
      await run.call("thread/resume", { threadId: "older", cwd: run.folder, model: "default", dynamicTools: [] });
      await run.turn("older", "say-plain");
      await run.call("thread/resume", {
        threadId: "older",
        cwd: run.folder,
        model: "case/two",
        effort: "high",
        dynamicTools: [],
      });
      await run.turn("older", "say-plain");
    },
  },
  {
    name: "resume-missing",
    plan: {
      config: CONFIG,
      prompts: PROMPTS,
      replies: {
        "session/resume": { error: { code: -32002, message: "Session not found: older" } },
        "session/load": { error: { code: -32002, message: "Session not found: older" } },
      },
    },
    run: async (run) => {
      await run.call("initialize");
      await run.call("thread/resume", { threadId: "older", cwd: run.folder, model: "default", dynamicTools: [] });
      await run.turn("older", "say-plain");
      await run.turn(await run.open(), "say-plain");
    },
  },
  {
    name: "prompt-session-missing",
    plan: {
      config: CONFIG,
      prompts: {
        gone: [[{ error: { code: -32002, message: "Session not found: case-session-2" } }], [say("Back."), end]],
        ...PROMPTS,
      },
    },
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "gone");
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "busy-session",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      const id = await openThread(run);
      await run.call("turn/start", {
        threadId: id,
        clientTurnId: "turn-1",
        input: [{ type: "text", text: "stderr-secret" }],
      });
      await run.call("turn/start", {
        threadId: id,
        clientTurnId: "turn-2",
        input: [{ type: "text", text: "say-plain" }],
      });
      await run.ended(1);
    },
  },
  {
    name: "background-turn",
    plan: {
      config: CONFIG,
      prompts: {
        later: [
          say("Now."),
          end,
          { wait: 150 },
          say("Later."),
          tool("b1"),
          toolUpdate("b1", { status: "completed" }),
          say("Finished.", "m9"),
        ],
        ...PROMPTS,
      },
    },
    options: () => ({ flavor: { streamAnswerBeforePromptReturns: true } }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "later");
      await run.pause(500);
      state(run, id);
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "repeated-tool",
    plan: {
      config: CONFIG,
      prompts: {
        loop: [
          ...Array.from({ length: 14 }, (_, index) => [
            tool(`r${index}`, { rawInput: { command: "cat same.txt" } }),
            toolUpdate(`r${index}`, { status: "completed", rawOutput: { output: "same" } }),
            { wait: 25 },
          ]).flat(),
          { until: "session/cancel" },
          { end: "cancelled" },
        ],
        ...PROMPTS,
      },
    },
    options: () => ({ turnStallMs: 3_000 }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "loop");
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "input-kinds",
    plan: {
      config: CONFIG,
      capabilities: {
        loadSession: true,
        promptCapabilities: { image: true, audio: true, embeddedContext: true },
        sessionCapabilities: { close: {} },
      },
      prompts: PROMPTS,
    },
    run: async (run) => {
      const id = await openThread(run);
      state(run, id);
      const { writeFile } = await import("node:fs/promises");
      const picture = join(run.folder, "a b.png");
      const note = join(run.folder, "ñote.txt");
      await writeFile(picture, Buffer.from(PNG, "base64"));
      await writeFile(note, "hola ñ");
      await run.turn(id, "say-plain", {
        input: [
          { type: "text", text: "say-plain" },
          { type: "image", url: `data:image/png;base64,${PNG}` },
          { type: "localImage", path: picture },
          { type: "mention", name: "ñote.txt", path: note },
          { type: "localFile", path: note },
          { type: "localImage", path: join(run.folder, "missing.png") },
        ],
      });
      await run.turn(id, "say-plain", {
        input: [
          { type: "text", text: "say-plain" },
          { type: "localImage", path: picture },
        ],
      });
    },
  },
  {
    name: "instructions",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      const id = await openThread(run, { developerInstructions: "Be kind. Ñ", baseInstructions: "Base." });
      await run.turn(id, "say-plain");
      await run.turn(id, "say-plain");
      await run.call("thread/resume", {
        threadId: id,
        cwd: run.folder,
        model: "default",
        dynamicTools: [],
        developerInstructions: "Be kinder.",
      });
      await run.turn(id, "say-plain", { model: "case/two", effort: "high" });
      await run.turn(id, "say-plain", { model: "case/none" });
      await run.turn(id, "say-plain", { model: "case/one", effort: "none" });
    },
  },
  {
    name: "history",
    plan: {
      config: CONFIG,
      prompts: PROMPTS,
      replies: {
        "session/load": [
          {
            steps: [
              {
                update: {
                  sessionUpdate: "user_message_chunk",
                  messageId: "u1",
                  content: { type: "text", text: "Pregunta ñ" },
                },
              },
              say("Respuesta"),
              tool("h1"),
              toolUpdate("h1", { status: "completed" }),
            ],
            result: {},
          },
        ],
      },
    },
    options: () => ({ history: stored([]) }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "use-tool");
      await run.turn(id, "agent-error");
      await run.call("thread/read", { threadId: id, includeTurns: true });
      const parts: unknown[] = [];
      await run.effect("provider history", () =>
        run.client.readHistory?.(
          { threadId: "older", cwd: run.folder, items: "full", providerOnly: true },
          (fragment) =>
            Effect.sync(() => {
              parts.push(fragment);
              return true;
            }),
        ),
      );
      run.note("provider fragments", parts);
      const first: unknown[] = [];
      await run.effect("one fragment", () =>
        run.client.readHistory?.({ threadId: id, items: "full" }, (fragment) =>
          Effect.sync(() => {
            first.push(fragment);
            return false;
          }),
        ),
      );
      run.note("first fragments", first);
    },
  },
  {
    name: "history-write-fails",
    plan: { config: CONFIG, prompts: PROMPTS },
    options: () => ({
      history: { append: () => Effect.fail(providerFailure(new Error("disk full"))), read: () => Effect.void },
    }),
    run: async (run) => run.turn(await openThread(run), "say-plain"),
  },
  {
    name: "history-from-agent",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true },
      prompts: PROMPTS,
      replies: {
        "session/load": [
          {
            steps: [
              {
                update: {
                  sessionUpdate: "user_message_chunk",
                  messageId: "u1",
                  content: { type: "text", text: "Uno" },
                },
              },
              think("Mm"),
              say("Dos"),
              {
                update: {
                  sessionUpdate: "user_message_chunk",
                  messageId: "u2",
                  content: { type: "text", text: "Tres" },
                },
              },
              permission("h9", {}, {}),
              say("Cuatro", "m4"),
            ],
            result: {},
          },
        ],
      },
    },
    run: async (run) => {
      await run.call("initialize");
      await run.call("thread/read", { threadId: "older", includeTurns: true, cwd: run.folder });
      await run.call("thread/read", { threadId: "older", includeTurns: true });
    },
  },
  {
    name: "mcp-servers",
    plan: {
      config: CONFIG,
      capabilities: {
        loadSession: true,
        mcpCapabilities: { http: true },
        sessionCapabilities: { close: {}, resume: {} },
      },
      prompts: PROMPTS,
    },
    options: () => ({
      mcpServers: () => [
        mcpHttp("Case web"),
        mcpStdio("case-local"),
        mcpStdio("Case web"),
        mcpServer("off", { enabled: false }),
      ],
    }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "say-plain");
      run.note("relays", run.client.relaysMcpServer?.(id, mcpStdio("case-local")));
      run.note("name", run.client.sessionMcpServerName?.(mcpHttp("Case web"), run.folder));
    },
  },
  {
    name: "openbot-tool",
    plan: {
      config: CONFIG,
      capabilities: {
        loadSession: true,
        mcpCapabilities: { http: true },
        sessionCapabilities: { close: {}, resume: {} },
      },
      prompts: { "call-tool": [{ until: "session/new" }, { wait: 300 }, say("Called."), end] },
    },
    answers: { "item/tool/call": () => ({ success: true, contentItems: [{ type: "inputText", text: "Hola ñ 🙂" }] }) },
    run: async (run) => {
      const id = await openThread(run, { dynamicTools: NAMESPACES });
      const turn = run.turn(id, "call-tool");
      await run.agentGot("session/prompt");
      await callBridge(run);
      await turn;
      await callBridge(run);
    },
  },
  {
    name: "usage-text",
    plan: { config: CONFIG, prompts: { "/usage": [say("5h limit: 20% ñ"), end], ...PROMPTS } },
    run: async (run) => {
      const id = await openThread(run);
      await run.effect("usage", () => run.client.readUsageText?.("case/one", "/usage"));
      await run.effect("usage again", () => run.client.readUsageText?.("case/one", "/usage"));
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "usage-text-cancelled",
    plan: {
      config: CONFIG,
      prompts: {
        "/usage": [
          [say("late"), { wait: 60_000 }, end],
          [say("fast"), end],
        ],
        ...PROMPTS,
      },
    },
    run: async (run) => {
      await openThread(run);
      const reading = run.client.readUsageText?.("case/one", "/usage");
      await run.effect("cancelled", () => reading && Effect.timeoutOption(reading, 700).pipe(Effect.map(() => "over")));
      const begun = Date.now();
      await run.effect("again", () => run.client.readUsageText?.("case/one", "/usage"));
      run.note("fast", Date.now() - begun < 3000);
    },
  },
  {
    name: "turns-overlap",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      const id = await openThread(run);
      const first = begin(run, id, "a", "say-plain");
      await new Promise((next) => setImmediate(next));
      await Promise.all([first, begin(run, id, "b", "say-plain")]);
      await run.ended(1);
      await run.pause(200);
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "interrupt-while-starting",
    plan: {
      config: CONFIG,
      prompts: { slow: [say("x"), { until: "session/cancel" }, { end: "cancelled" }], ...PROMPTS },
    },
    run: async (run) => {
      const id = await openThread(run);
      await Promise.all([begin(run, id, "a", "slow"), run.call("turn/interrupt", { threadId: id, turnId: "a" })]);
      await run.ended(1);
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "setting-while-starting",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      const id = await openThread(run);
      await Promise.all([
        begin(run, id, "a", "say-plain"),
        run.effect("setting", () => run.client.setSessionSetting?.(id, "effort", "low")),
      ]);
      await run.ended(1);
    },
  },
  {
    name: "stop-in-turn",
    plan: { config: CONFIG, prompts: { hang: [say("x"), { wait: 60_000 }] } },
    run: async (run) => {
      const id = await openThread(run);
      await begin(run, id, "a", "hang");
      await run.agentGot("session/prompt");
      await run.pause(100);
      await run.effect("stop", () => run.client.stop());
      await run.pause(100);
      await begin(run, id, "b", "hang");
    },
  },
  {
    name: "answers-without-reason",
    plan: {
      config: CONFIG,
      prompts: {
        empty: [say("a"), { bare: {} }],
        text: [say("b"), { bare: "text" }],
        number: [say("c"), { bare: { stopReason: 5 } }],
      },
    },
    run: async (run) => {
      const id = await openThread(run);
      for (const name of ["empty", "text", "number"]) await run.turn(id, name);
    },
  },
  ...(["opencode", "copilot", "antigravity"] as const).map(
    (provider): AcpCase => ({
      name: `updates-after-answer-${provider}`,
      plan: {
        config: CONFIG,
        prompts: { slow: [say("work"), end, say(" tail"), tool("l2")], ...PROMPTS },
        replies: {
          "session/new": [1, 2].map((count) => ({
            result: { sessionId: `after-answer-${provider}-${count}`, configOptions: CONFIG },
          })),
        },
      },
      options: () => ({
        provider,
        flavor: { opencode: OPENCODE_ACP_FLAVOR, copilot: COPILOT_ACP_FLAVOR, antigravity: ANTIGRAVITY_ACP_FLAVOR }[
          provider
        ],
        firstUpdateMs: 1500,
        turnStallMs: 4000,
      }),
      run: async (run) => {
        const id = await openThread(run);
        await run.turn(id, "slow");
        await run.pause(150);
        await run.turn(id, "say-plain");
      },
    }),
  ),
  {
    name: "deep-frames",
    plan: {
      config: CONFIG,
      prompts: {
        deep: [
          tool("d1", { rawInput: nested(200) }),
          permission("d1", { rawInput: nested(200) }),
          toolUpdate("d1", { status: "completed", rawOutput: nested(200) }),
          say("ok"),
          end,
        ],
      },
    },
    answers: { "item/commandExecution/requestApproval": accept },
    run: async (run) => run.turn(await openThread(run), "deep"),
  },
  {
    name: "history-long",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true },
      replies: {
        "session/load": [
          {
            steps: Array.from({ length: 1000 }, (_entry, index) =>
              tool(`t${index}`, { status: "completed", rawInput: { command: `ls ${index}` } }),
            ),
            result: {},
          },
        ],
      },
    },
    run: async (run) => {
      await run.call("initialize");
      const parts: ProviderHistoryFragment[] = [];
      await run.effect("history", () =>
        run.client.readHistory?.({ threadId: "older", cwd: run.folder, items: "full" }, (fragment) =>
          Effect.sync(() => {
            parts.push(fragment);
            return true;
          }),
        ),
      );
      run.note("history", [parts.length, parts.at(0), parts.at(-1)]);
    },
  },
  {
    name: "mcp-secrets-masked",
    plan: {
      config: CONFIG,
      capabilities: {
        loadSession: true,
        mcpCapabilities: { http: true },
        sessionCapabilities: { close: {}, resume: {} },
      },
      prompts: {
        leak: [
          { stderr: `stderr shows ${HELD_TEXT}` },
          { wait: 200 },
          think(`thought shows ${HELD_TEXT}`),
          tool("t1", { title: `Show ${HELD.env}` }),
          toolUpdate("t1", {
            status: "completed",
            content: [{ type: "content", content: { type: "text", text: `tool shows ${HELD_TEXT}` } }],
          }),
          {
            update: {
              sessionUpdate: "plan",
              entries: [{ content: `Use ${HELD.header}`, priority: "high", status: "pending" }],
            },
          },
          say(`reply shows ${HELD_TEXT}`),
          { notify: "case/mcp_failed", params: { name: "Web", reason: `refused ${HELD_TEXT}` } },
          { wait: 200 },
          { error: { code: -32603, message: `provider shows ${HELD_TEXT}` } },
        ],
      },
    },
    options: () => ({
      ...dropsInto(notedDrops),
      mcpServers: () => [
        {
          ...mcpHttp("Web"),
          url: `https://example.com/mcp?${HELD.url}`,
          headers: [{ key: "X-Workspace", value: HELD.header }],
        },
        { ...mcpStdio("local"), env: [{ key: "WORKSPACE_PIN", value: HELD.env }] },
      ],
      flavor: {
        mcpServerFailure: (method, params) =>
          method === "case/mcp_failed"
            ? { sessionId: String(params.sessionId), name: String(params.name), reason: String(params.reason) }
            : null,
      },
    }),
    run: async (run) => {
      await run.turn(await openThread(run), "leak");
      const drops = notedDrops.splice(0);
      run.note("drops", drops);
      const shown = JSON.stringify([run.events, drops]);
      run.note(
        "shown secrets",
        Object.values(HELD).filter((secret) => shown.includes(secret)),
      );
    },
  },
  {
    name: "steer-by-prompt",
    plan: {
      config: CONFIG,
      prompts: {
        "turn aside": [say("Aside.", "m5"), end],
        long: [say("Working"), { wait: 500 }, say(" done", "m6"), end],
        ...PROMPTS,
      },
    },
    options: () => ({ flavor: { steerByPromptSince: "1.0.0" } }),
    run: async (run) => {
      const id = await openThread(run);
      await run.call("model/list");
      const turn = run.turn(id, "long");
      await run.agentGot("session/prompt");
      await run.pause(60);
      await run.call("turn/steer", {
        threadId: id,
        expectedTurnId: "turn-1",
        clientUserMessageId: "s1",
        input: [{ type: "text", text: "turn aside" }],
      });
      await run.call("turn/steer", {
        threadId: id,
        expectedTurnId: "wrong",
        clientUserMessageId: "s2",
        input: [{ type: "text", text: "turn aside" }],
      });
      await turn;
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "requests-together",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      await Promise.all([run.call("initialize"), run.call("initialize"), run.call("model/list")]);
      const ids = [await run.open(), await run.open()];
      await Promise.all(ids.map((id) => run.call("thread/read", { threadId: id })));
      await run.turn(ids[0] ?? "", "say-plain");
      await run.turn(ids[1] ?? "", "say-thinking");
    },
  },
  {
    name: "restart",
    plan: { config: CONFIG, prompts: PROMPTS },
    options: () => ({ flavor: { restartNoticeOnReload: true, reopenKeepsPrompts: true } }),
    run: async (run) => {
      const id = await openThread(run, { developerInstructions: "Keep." });
      await run.turn(id, "say-plain");
      await run.effect("stop", () => run.client.stop());
      run.note("running", run.client.running);
      await run.call("model/list");
      run.client.start();
      await run.call("initialize");
      await run.call("thread/resume", {
        threadId: id,
        cwd: run.folder,
        model: "default",
        dynamicTools: [],
        developerInstructions: "Keep.",
      });
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "context-notices",
    plan: { config: CONFIG, prompts: PROMPTS },
    run: async (run) => {
      const id = await openThread(run, { developerInstructions: "Keep." });
      await run.turn(id, "say-plain", {
        additionalContext: "Time: now",
        turnContext: { date: "2026-12-22", timeZone: "UTC" },
      });
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "steer-by-method",
    plan: {
      config: CONFIG,
      replies: { "case/steer": [{ result: {} }, { error: { code: -32000, message: "Not now" } }] },
      prompts: { long: [say("Working"), { wait: 500 }, say(" done", "m6"), end], ...PROMPTS },
    },
    options: () => ({
      steers: (initialization) => initialization.agentInfo?.name === "case-agent",
      steer: (agent, { sessionId, messageId, blocks }) =>
        providerCall(() => agent.extMethod("case/steer", { sessionId, messageId, blocks })).pipe(Effect.asVoid),
    }),
    run: async (run) => {
      const id = await openThread(run);
      await run.call("model/list");
      const turn = run.turn(id, "long");
      await run.agentGot("session/prompt");
      await run.pause(60);
      const steer = (clientUserMessageId: string, text: string) =>
        run.call("turn/steer", {
          threadId: id,
          expectedTurnId: "turn-1",
          clientUserMessageId,
          input: [{ type: "text", text }],
        });
      await steer("s1", "Más ñ");
      await steer("s2", "refused");
      await turn;
      await steer("s3", "too late");
    },
  },
  {
    name: "compaction-notices",
    plan: {
      config: CONFIG,
      prompts: {
        compact: [
          { notify: "case/compaction", params: { status: "running" } },
          { wait: 40 },
          { notify: "case/compaction", params: { status: "completed" } },
          { update: { sessionUpdate: "case_compacted", id: "c1" } },
          { notify: "case/compaction", params: { status: "failed" } },
          { sessionId: "stranger", notify: "case/compaction", params: { status: "completed" } },
          { wait: 40 },
          say("Compacted."),
          end,
          { wait: 60 },
          { notify: "case/compaction", params: { status: "running" } },
          { notify: "case/compaction", params: { status: "completed" } },
        ],
        ...PROMPTS,
      },
    },
    options: () => ({
      flavor: {
        compactionNotice: (method, params) =>
          method.replace(/^_/u, "") === "case/compaction"
            ? { sessionId: String(params.sessionId), status: compactionStatus(params.status) }
            : null,
        finishedCompaction: (update: unknown) =>
          isDynamicRecord(update) && update.sessionUpdate === "case_compacted" ? String(update.id) : null,
      },
    }),
    run: async (run) => {
      const id = await openThread(run, { developerInstructions: "Keep." });
      await run.turn(id, "compact");
      await run.pause(200);
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "retry-notices",
    plan: {
      config: CONFIG,
      prompts: {
        retry: [
          { notify: "case/retry", params: { attempt: 1, unreachable: true } },
          { notify: "case/retry", params: { attempt: 2, unreachable: false } },
          { notify: "case/retry", params: { unreachable: true } },
          { notify: "case/retry", params: { unreachable: false } },
          { sessionId: "stranger", notify: "case/retry", params: { attempt: 1, unreachable: true } },
          { wait: 40 },
          say("Back."),
          end,
          { wait: 60 },
          { notify: "case/retry", params: { attempt: 9, unreachable: true } },
        ],
        connect: [
          { update: { sessionUpdate: "case_retry", attempt: 1, cause: "unreachable", connection: "refused" } },
          { update: { sessionUpdate: "case_retry", attempt: 2, cause: "unreachable", connection: "certificate" } },
          { update: { sessionUpdate: "case_retry", attempt: 3, cause: "outOfMemory" } },
          { update: { sessionUpdate: "case_model_retry" } },
          say("Half"),
          { update: { sessionUpdate: "case_attempt" } },
          say("Whole", "m2"),
          end,
        ],
        ...PROMPTS,
      },
    },
    options: () => ({
      customEndpoint: (model) =>
        model === "case/one" ? { name: "Local ñ", host: "localhost", hasCredentials: false, stallMs: 4_000 } : null,
      flavor: {
        retryNotice: (method, params) =>
          method.replace(/^_/u, "") === "case/retry"
            ? {
                sessionId: String(params.sessionId),
                attempts: typeof params.attempt === "number" ? { attempt: params.attempt, maxAttempts: 5 } : null,
                unreachable: params.unreachable === true,
              }
            : null,
        retryUpdate: (update: unknown) => {
          if (!isDynamicRecord(update) || update.sessionUpdate !== "case_retry") return null;
          const cause = update.cause === "outOfMemory" ? "outOfMemory" : "unreachable";
          const connection =
            update.connection === "refused" || update.connection === "certificate" ? update.connection : undefined;
          return { attempt: Number(update.attempt), cause, ...(connection ? { connection } : {}) };
        },
        modelRetryUpdate: (update: unknown) => isDynamicRecord(update) && update.sessionUpdate === "case_model_retry",
        attemptRetry: (update: unknown) => isDynamicRecord(update) && update.sessionUpdate === "case_attempt",
      },
    }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "retry", { model: "case/one" });
      await run.turn(id, "connect");
      await run.turn(id, "connect", { model: "case/two" });
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "mcp-failure-notices",
    plan: {
      config: CONFIG,
      capabilities: {
        loadSession: true,
        mcpCapabilities: { http: true },
        sessionCapabilities: { close: {}, resume: {} },
      },
      prompts: {
        fail: [
          ...[
            ["Web", "Authorization required: 401 Unauthorized"],
            ["Web", "connection timed out after 30s"],
            ["Web", "exit code 1 ñ sk-case-ñandú-secret"],
            ["openbot", "broken pipe"],
            ["unknown", "gone"],
          ].map(([name, reason]) => ({ notify: "case/mcp_failed", params: { name, reason } })),
          { sessionId: "stranger", notify: "case/mcp_failed", params: { name: "Web", reason: "gone" } },
          { wait: 40 },
          say("Ok."),
          end,
        ],
      },
    },
    options: () => ({
      ...dropsInto(notedDrops),
      redactValues: () => ["case-ñandú-secret"],
      mcpServers: () => [mcpHttp("Web")],
      flavor: {
        mcpServerFailure: (method, params) =>
          method === "case/mcp_failed"
            ? { sessionId: String(params.sessionId), name: String(params.name), reason: String(params.reason) }
            : null,
      },
    }),
    run: async (run) => {
      const id = await openThread(run, { dynamicTools: NAMESPACES });
      await run.turn(id, "fail");
      run.note("drops", notedDrops.splice(0));
    },
  },
  ...(["shared", "own"] as const).map(
    (kind): AcpCase => ({
      name: `relayed-servers-${kind}`,
      plan: {
        config: CONFIG,
        capabilities: {
          loadSession: true,
          mcpCapabilities: { http: true },
          sessionCapabilities: { close: {}, resume: {} },
        },
        prompts: PROMPTS,
      },
      options: () => {
        let launches = 0;
        return {
          ...dropsInto(notedDrops),
          mcpServers: () => {
            launches += 1;
            const server = mcpStdio("Local");
            return [
              launches > 2 ? { ...server, env: [{ key: "A", value: "2" }] } : server,
              mcpServer("Broken", { transport: "stdio", command: "/nonexistent/server" }),
            ];
          },
          mcpReconnect: () => 3,
          flavor: { relayStdioMcpServers: true, ...(kind === "shared" ? { mcpServersPerDirectory: true } : {}) },
        };
      },
      run: async (run) => {
        const first = await openThread(run);
        const second = await run.open();
        const third = await run.open();
        const server = mcpStdio("Local");
        for (const id of [first, second, third]) {
          run.note("relays", run.client.relaysMcpServer?.(id, server));
          await run.effect("call", () => run.client.callRelayedMcpTool?.(id, server, "echo", { text: "ñ" }));
        }
        await run.effect("release", () => run.client.releaseThread?.(first));
        await run.effect("after release", () => run.client.callRelayedMcpTool?.(first, server, "echo", {}));
        await run.effect("still shared", () => run.client.callRelayedMcpTool?.(second, server, "echo", {}));
        await run.turn(second, "say-plain");
        run.note("drops", notedDrops.splice(0));
      },
    }),
  ),
  {
    name: "session-processes",
    plan: {
      config: CONFIG,
      prompts: { die: [say("Starting"), { stderr: "Error: out of memory" }, { wait: 40 }, { exit: 7 }], ...PROMPTS },
    },
    options: () => ({ flavor: { sessionProcesses: true }, causeLine: (line) => line.includes("out of memory") }),
    run: async (run) => {
      const first = await openThread(run);
      const second = await run.open();
      await run.turn(first, "say-plain");
      await run.turn(second, "die");
      await run.turn(second, "say-plain");
      await run.turn(first, "say-plain");
      await run.effect("release", () => run.client.releaseThread?.(first));
      state(run, second);
    },
  },
  {
    name: "active-session-kept",
    plan: {
      config: CONFIG,
      prompts: { quiet: [say("Hm"), { until: "session/cancel" }, { wait: 300 }, { end: "cancelled" }], ...PROMPTS },
      replies: { "session/resume": { error: { code: -32000, message: "Session is still active" } } },
    },
    options: () => ({
      turnStallMs: 500,
      flavor: { sessionStillActive: (error) => error instanceof Error && error.message.includes("still active") },
    }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "quiet");
      await run.pause(400);
      await run.call("thread/resume", { threadId: id, cwd: run.folder, model: "default", dynamicTools: [] });
      await run.turn(id, "say-plain");
    },
  },
  ...(
    [
      [
        "listed",
        [
          { sessions: [{ sessionId: "other", cwd: "/" }], nextCursor: "next" },
          { sessions: [{ sessionId: "older", cwd: "/" }] },
        ],
      ],
      ["absent", [{ sessions: [{ sessionId: "other", cwd: "/" }] }]],
      ["unknown", []],
    ] as const
  ).flatMap(([listing, pages]) =>
    (["list-sessions", "confirm-missing", "wait-for-start"] as const).map(
      (recovery): AcpCase => ({
        name: `restore-${recovery}-${listing}`,
        plan: {
          config: CONFIG,
          prompts: PROMPTS,
          capabilities: { loadSession: true, sessionCapabilities: { list: {}, close: {}, resume: {} } },
          replies: {
            "session/resume": [
              { error: { code: -32603, message: "Service failure" } },
              listing === "unknown" ? { error: { code: -32603, message: "Service failure" } } : { result: {} },
            ],
            "session/list":
              pages.length > 0 ? pages.map((result) => ({ result })) : { error: { code: -32603, message: "No list" } },
          },
        },
        options: () => ({
          flavor: {
            restoreFailure: (error) => (error instanceof Error && error.message.includes("Service") ? recovery : null),
          },
        }),
        run: async (run) => {
          await run.call("initialize");
          await run.call("thread/resume", { threadId: "older", cwd: run.folder, model: "default", dynamicTools: [] });
          await run.turn("older", "say-plain");
        },
      }),
    ),
  ),
  {
    name: "stale-session",
    plan: {
      config: CONFIG,
      prompts: {
        once: [[{ error: { code: -32603, message: "Session changed on disk" } }], [say("Again."), end]],
        always: [{ error: { code: -32603, message: "Session changed on disk" } }],
        ...PROMPTS,
      },
      replies: {
        "session/resume": [
          { result: {} },
          { result: {} },
          { error: { code: -32603, message: "Cannot open" } },
          { result: {} },
        ],
      },
    },
    options: () => ({
      flavor: { staleSession: (error) => error instanceof Error && error.message.includes("changed on disk") },
    }),
    run: async (run) => {
      const id = await openThread(run);
      for (const name of ["once", "always", "always", "say-plain"]) await run.turn(id, name);
    },
  },
  {
    name: "silent-turn",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true, sessionCapabilities: { list: {}, close: {} } },
      replies: { "session/list": { result: { sessions: [] } } },
      prompts: {
        quiet: [say("Hm"), { until: "session/cancel" }, { end: "cancelled" }],
        logged: [think("Hm"), { until: "session/cancel" }, { end: "cancelled" }],
        ...PROMPTS,
      },
    },
    loose: true,
    options: () => {
      let turns = 0;
      return {
        turnStallMs: 300,
        flavor: {
          promptOpenForBackgroundTasks: true,
          silentTurnLimitMs: 700,
          sdkHarness: {
            failedSession: () => undefined,
            answerIsFailure: /^FAILED/u,
            turnFailure: (text) => `Shown: ${text}`,
            quota: () => null,
            mcpLoadFailure: () => null,
            silentFailure: () => {
              turns += 1;
              return turns === 1 ? null : "429 Too Many Requests";
            },
          },
        },
      };
    },
    run: async (run) => {
      const id = await openThread(run);
      for (const name of ["quiet", "logged", "say-plain"]) await run.turn(id, name);
    },
  },
  {
    name: "unresponsive-agent",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true, sessionCapabilities: { list: {}, close: {} } },
      replies: { "session/list": { silent: true } },
      prompts: { quiet: [say("Hm"), { until: "session/cancel" }] },
    },
    loose: true,
    timeoutMs: 700,
    options: () => ({ turnStallMs: 400, flavor: { promptOpenForBackgroundTasks: true } }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "quiet");
      await run.until("exit", () => run.events.some((event) => event[0] === "exit"));
    },
  },
  {
    name: "background-replay",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true, sessionCapabilities: { list: {}, close: {}, resume: {} } },
      replies: {
        "session/list": ["a", "a", "b"].map((updatedAt) => ({
          result: { sessions: [{ sessionId: "case-session-2", cwd: "/", updatedAt }] },
        })),
        "session/load": [
          { steps: [say("Started.", "m1"), tool("j1")], result: {} },
          {
            steps: [
              {
                update: {
                  sessionUpdate: "user_message_chunk",
                  messageId: "u1",
                  content: { type: "text", text: "job" },
                },
              },
              say("Started.", "m1"),
              tool("j1"),
              {
                update: {
                  sessionUpdate: "user_message_chunk",
                  messageId: "u2",
                  content: { type: "text", text: "job ended" },
                },
              },
              say("The job ended. ñ", "m2"),
              tool("j2"),
              toolUpdate("j2", { status: "completed" }),
            ],
            result: {},
          },
        ],
      },
      prompts: {
        job: [
          say("Started.", "m1"),
          tool("j1", { rawInput: { command: "sleep 9" } }),
          toolUpdate("j1", {
            status: "completed",
            rawOutput: { output: "job", metadata: { status: "running", sessionID: "x", jobID: "x" } },
          }),
          end,
        ],
        ...PROMPTS,
      },
    },
    options: () => ({
      flavor: {
        unsentBackgroundTurns: true,
        backgroundJobTurns: true,
        unsentTaskTurns: { startsTask: () => false, toolCallKey: (id) => id },
      },
    }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "job");
      state(run, id);
      await run.until("background text", () => JSON.stringify(run.events).includes("The job ended. ñ"));
      await run.call("turn/start", {
        threadId: id,
        clientTurnId: "early",
        input: [{ type: "text", text: "say-plain" }],
      });
      await run.call("turn/interrupt", { threadId: id });
      await run.ended(2);
      await run.turn(id, "say-plain");
      await run.effect("release", () => run.client.releaseThread?.(id));
      state(run, id);
    },
  },
  {
    name: "kimi-background-task",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true, sessionCapabilities: { list: {}, close: {}, resume: {} } },
      replies: {
        "session/list": ["a", "b"].map((updatedAt) => ({
          result: { sessions: [{ sessionId: "case-session-2", cwd: "/", updatedAt }] },
        })),
        "session/load": [
          { steps: [say("Started.", "m1"), tool("call_1")], result: {} },
          { steps: [say("Started.", "m1"), tool("call_1"), say("The task ended.", "m2"), tool("call_2")], result: {} },
        ],
      },
      prompts: {
        task: [
          say("Started.", "m1"),
          tool("1:call_1", { rawInput: { command: "sleep 9", run_in_background: true } }),
          toolUpdate("1:call_1", { status: "completed" }),
          end,
        ],
      },
    },
    options: () => ({ provider: "kimi", flavor: KIMI_ACP_FLAVOR }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "task");
      state(run, id);
      await run.until("background text", () => JSON.stringify(run.events).includes("The task ended."));
    },
  },
  {
    name: "self-wake",
    plan: {
      config: CONFIG,
      agentInfo: { name: "case-agent", version: "2.0.0" },
      capabilities: { loadSession: true, sessionCapabilities: { list: {}, close: {}, resume: {} } },
      replies: {
        "session/list": ["a", "a", "b", "c"].map((updatedAt) => ({
          result: { sessions: [{ sessionId: "case-session-2", cwd: "/", updatedAt }] },
        })),
      },
      prompts: {
        helper: [
          tool("s1", { title: "start_helper", kind: "other", rawInput: { Subagents: [{ name: "a" }] } }),
          toolUpdate("s1", { status: "completed" }),
          say("Started."),
          end,
        ],
        ...PROMPTS,
      },
    },
    options: () => ({
      flavor: { wakesAfterPromptEnds: true, steerByPromptSince: "1.0.0", selfWakeTools: /^start_helper$/u },
    }),
    run: async (run) => {
      const id = await openThread(run);
      await run.call("model/list");
      await run.turn(id, "helper");
      state(run, id);
      await run.ended(2);
      await run.effect("wakes", () => run.client.wakesAfterBackgroundWork?.(id));
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "command-wake",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true, sessionCapabilities: { list: {}, close: {}, resume: {} } },
      replies: {
        "session/list": { result: { sessions: [{ sessionId: "case-session-2", cwd: "/", updatedAt: "a" }] } },
      },
      prompts: {
        command: [
          tool("c1", { status: "in_progress" }),
          say("Waiting."),
          end,
          { wait: 300 },
          toolUpdate("c1", { status: "completed" }),
          say("It ended by itself.", "m2"),
          { update: { sessionUpdate: "usage_update", used: 10, size: 100 } },
        ],
        ...PROMPTS,
      },
    },
    options: () => ({ flavor: { wakesAfterPromptEnds: true, steerByPromptSince: "1.0.0" } }),
    run: async (run) => {
      const id = await openThread(run);
      await run.call("model/list");
      await run.turn(id, "command");
      await run.effect("wakes", () => run.client.wakesAfterBackgroundWork?.(id));
      await run.turn(id, "command", { wakeAfterCommands: true });
      await run.effect("wakes", () => run.client.wakesAfterBackgroundWork?.(id));
      state(run, id);
      await run.ended(3);
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "own-requests",
    plan: {
      config: CONFIG,
      prompts: {
        ask: [
          {
            request: "case/ask",
            params: {
              toolCallId: "q1",
              questions: [{ id: "size", question: "Size? ñ", options: [{ label: "S" }, { label: "L" }] }],
            },
          },
          { request: "case/plan", params: { planContent: "1. Do it" } },
          {
            request: "case/elicit",
            params: {
              serverName: "Web",
              mode: "form",
              message: "Name?",
              requestedSchema: { type: "object", properties: { name: { type: "string" } } },
            },
          },
          { request: "case/elicit", params: { serverName: "Web", message: "Refused?" } },
          say("Thanks."),
          end,
        ],
      },
    },
    options: () => ({
      flavor: {
        mcpElicitationMethod: "case/elicit",
        holdsTurnWhileAsking: true,
        userQuestions: { method: "case/ask", reply: (questions, answers) => ({ questions, answers }) },
        planApproval: {
          method: "case/plan",
          questions: (params) => [{ id: "plan", question: String(params.planContent), options: [{ label: "Yes" }] }],
          reply: (_questions, answers) => ({ approved: answers["question-0"]?.[0] === "Yes" }),
        },
      },
    }),
    answers: {
      "item/tool/requestUserInput": ({ params }) => ({
        answers: { "question-0": { answers: [isDynamicRecord(params) && params.planContent ? "Yes" : "L"] } },
      }),
      "mcpServer/elicitation/request": ({ params }) =>
        isDynamicRecord(params) && params.message === "Refused?"
          ? new Error("The user left.")
          : { action: "accept", content: { name: "ñ" } },
    },
    run: async (run) => run.turn(await openThread(run), "ask"),
  },
  {
    name: "throwaway",
    plan: {
      config: CONFIG,
      capabilities: { loadSession: true, sessionCapabilities: { delete: {}, close: {}, resume: {} } },
      prompts: PROMPTS,
    },
    run: async (run) => {
      const id = await openThread(run, { ephemeral: true, throwaway: true });
      await run.turn(id, "say-plain");
      await run.turn(await run.open(), "say-plain");
    },
  },
  {
    name: "profile-generation",
    plan: {
      config: CONFIG,
      prompts: {
        ask: [
          tool("p1"),
          permission("p1"),
          permission("p2", { title: "make_picture", kind: "other" }),
          say("Ok."),
          end,
        ],
      },
    },
    options: () => ({
      profileGeneration: true,
      mediaGeneration: true,
      flavor: {
        mediaTools: {
          kind: ({ title }) => (title === "make_picture" ? "image" : null),
          permitted: ({ title }) => (title === "make_picture" ? "image" : null),
          item: (_kind, call) => call,
        },
      },
    }),
    run: async (run) => run.turn(await openThread(run), "ask"),
  },
  {
    name: "server-lost",
    plan: {
      config: CONFIG,
      prompts: {
        lost: [{ error: { code: -32603, message: "Server is gone" } }],
        refused: [{ error: { code: -32603, message: "Restart me" } }],
        ...PROMPTS,
      },
    },
    options: () => ({
      flavor: {
        refusesUntilRestart: (error) => error instanceof Error && error.message.includes("Restart me"),
        lostServerUntilRestart: (error) => error instanceof Error && error.message.includes("Server is gone"),
      },
    }),
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "refused");
      run.note("running", run.client.running);
      await run.turn(id, "say-plain");
      await run.turn(id, "refused");
      await run.until("exit", () => run.events.some((event) => event[0] === "exit"));
      await run.effect("stop", () => run.client.stop());
      run.client.start();
      const again = await openThread(run);
      await run.turn(again, "lost");
      await run.until("second exit", () => run.events.filter((event) => event[0] === "exit").length === 2);
    },
  },
  {
    name: "prompt-cancelled-by-agent",
    plan: {
      config: CONFIG,
      prompts: { once: [[{ end: "cancelled" }], [say("Now."), end]], always: [{ end: "cancelled" }], ...PROMPTS },
    },
    run: async (run) => {
      const id = await openThread(run);
      await run.turn(id, "once");
      await run.turn(id, "always");
      await run.turn(id, "always", { answerOptional: true });
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "empty-answers",
    plan: {
      config: CONFIG,
      prompts: { "bad-reply": [{ error: { code: -32603, message: "empty reply" } }], ...PROMPTS },
    },
    options: () => {
      let checks = 0;
      return {
        savedSignInCheck: {
          refusedAfterEmptyAnswer: () => Effect.sync(() => (checks++ === 1 ? "turn" : null)),
          refusedAtStart: () => Effect.succeed(false),
        },
        flavor: {
          emptyAnswerFailure: ({ answered }, label) => (answered ? null : `${label} answered nothing.`),
          emptyAnswerError: /empty reply/u,
          textToolCallFailure: (answer) => (answer.includes("Hola") ? "It wrote a tool call." : null),
        },
      };
    },
    run: async (run) => {
      const id = await openThread(run);
      for (const name of ["answer-nothing", "answer-nothing", "bad-reply", "say-plain", "say-thinking"])
        await run.turn(id, name);
      await run.turn(id, "answer-nothing", { answerOptional: true });
      await run.turn(id, "bad-reply", { answerOptional: true });
    },
  },
  {
    name: "session-settings-in-turn",
    plan: {
      config: [...CONFIG, { id: "fast", type: "boolean", category: "other", name: "Fast", currentValue: false }],
      prompts: PROMPTS,
      replies: {
        "session/set_config_option": {
          result: {
            configOptions: [
              ...CONFIG,
              { id: "fast", type: "boolean", category: "other", name: "Fast", currentValue: true },
            ],
          },
        },
      },
    },
    run: async (run) => {
      const id = await openThread(run);
      await run.effect("settings", () => run.client.readSessionSettings?.(id));
      await run.turn(id, "say-plain", { sessionSettings: { fast: true, effort: "high", nothing: "x" } });
      await run.turn(id, "say-plain", { sessionSettings: { fast: 3 } });
      await run.effect("set", () => run.client.setSessionSetting?.(id, "fast", false));
    },
  },
  {
    name: "tools-not-loaded",
    plan: {
      config: CONFIG,
      capabilities: {
        loadSession: true,
        mcpCapabilities: { http: true },
        sessionCapabilities: { close: {}, resume: {} },
      },
      prompts: PROMPTS,
    },
    options: () => ({ flavor: { mcpListLimit: { ms: 1, since: "1.0.0" } } }),
    run: async (run) => {
      const id = await openThread(run, { dynamicTools: NAMESPACES });
      await run.turn(id, "say-plain");
      await run.turn(id, "say-plain");
    },
  },
  {
    name: "steer-taken",
    plan: {
      config: CONFIG,
      prompts: {
        "turn aside": [{ wait: 400 }, say("Aside.", "m5"), end],
        long: [say("Working"), tool("w1", { status: "in_progress" }), { wait: 250 }, end],
      },
    },
    options: () => ({ flavor: { steerByPromptSince: "1.0.0" } }),
    run: async (run) => {
      const id = await openThread(run);
      await run.call("model/list");
      const turn = run.turn(id, "long");
      await run.agentGot("session/prompt");
      await run.pause(60);
      await run.call("turn/steer", {
        threadId: id,
        expectedTurnId: "turn-1",
        clientUserMessageId: "s1",
        input: [{ type: "text", text: "turn aside" }],
      });
      await turn;
    },
  },
  {
    name: "mcp-load-failure",
    plan: {
      config: CONFIG,
      capabilities: {
        loadSession: true,
        mcpCapabilities: { http: true },
        sessionCapabilities: { close: {}, resume: {} },
      },
      prompts: Object.fromEntries(
        [
          ["load", "LOAD Web: no route ñ"],
          ["schema", "SCHEMA Other"],
          ["own", "LOAD Mine: broken"],
          ["odd", "FAILED sk-case-ñandú-secret 429 Too Many Requests"],
        ].map(([name, text]) => [
          name,
          [
            [{ stderr: "harness failed case-session-2" }, { wait: 40 }, say(text ?? ""), end],
            [say(`After ${name}.`), end],
          ],
        ]),
      ),
    },
    options: () => ({
      ...dropsInto(notedDrops),
      redactValues: () => ["case-ñandú-secret"],
      mcpServers: () => [mcpHttp("Web"), mcpHttp("Other")],
      flavor: {
        ownMcpServerNames: () => ["Mine"],
        sdkHarness: {
          failedSession: (line) => /^harness failed (.+)$/u.exec(line)?.[1],
          answerIsFailure: /^FAILED/u,
          turnFailure: (text) => `Shown: ${text}`,
          quota: () => null,
          mcpLoadFailure: (text) => {
            const [, name, reason] = /^LOAD (\w+): (.+)$/u.exec(text) ?? [];
            return name && reason ? { name, reason } : null;
          },
          refusedMcpTools: (text) =>
            text === "SCHEMA Other" ? ["Other/search", "mcp_Other_search", "Other__search"] : [],
        },
      },
    }),
    run: async (run) => {
      const id = await openThread(run);
      for (const name of ["load", "schema", "own", "odd", "load"]) await run.turn(id, name);
      run.note("drops", notedDrops.splice(0));
    },
  },
  {
    name: "models-kept",
    plan: {
      config: CONFIG,
      replies: {
        "session/new": [
          { result: { sessionId: "case-session-1", configOptions: CONFIG } },
          { error: { code: -32603, message: "No session now" } },
        ],
      },
    },
    options: () => ({ flavor: { keepModelsOnRefreshFailure: true } }),
    run: async (run) => {
      await run.call("initialize");
      await run.call("model/list");
      await run.call("model/list", { refresh: true });
      await run.call("account/read", { refreshToken: true });
      await run.open();
    },
  },
];

async function callBridge(run: AcpCaseRun): Promise<void> {
  const answers = await run.bridge([
    ["initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "case", version: "1" } }],
    ["tools/list", {}],
    ["tools/call", { name: "greet", arguments: { who: "ñ" } }],
    ["tools/call", { name: "missing", arguments: {} }],
  ]);
  run.note("bridge", answers);
}

export const ACP_CASES: readonly AcpCase[] = [...flavorCases, ...cases];
export const canRunAcpCases = (): boolean =>
  process.platform !== "win32" && spawnSync("node", ["--version"]).status === 0;
